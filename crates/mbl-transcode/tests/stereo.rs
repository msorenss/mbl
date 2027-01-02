#![allow(clippy::unwrap_used, clippy::disallowed_methods)]
//! 3D pictures through real FFmpeg: a full side-by-side picture squeezed to half keeps square
//! pixels and each eye in its half, and burned-in subtitles (text and image) land in both eyes.

use std::path::{Path, PathBuf};

use camino::Utf8PathBuf;
use mbl_core::video_layout::Packing;
use mbl_transcode::{
    AudioOp, Backend, Eyes, FfmpegCaps, HlsOutput, Pipeline, Rendition, SubtitleOp, VideoCodec,
    VideoOp, build_args,
};

/// A PGS subtitle file: an 8×8 white square at (`x`, `y`) on a `w`×`h` canvas, shown 0–3 s.
fn pgs_square(w: u16, h: u16, x: u16, y: u16) -> Vec<u8> {
    fn segment(out: &mut Vec<u8>, pts: u32, kind: u8, data: &[u8]) {
        out.extend(b"PG");
        out.extend(pts.to_be_bytes());
        out.extend(0_u32.to_be_bytes());
        out.push(kind);
        out.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(data);
    }
    let [w0, w1] = w.to_be_bytes();
    let [h0, h1] = h.to_be_bytes();
    let [x0, x1] = x.to_be_bytes();
    let [y0, y1] = y.to_be_bytes();
    let composition = [w0, w1, h0, h1, 0x10, 0, 0, 0x80, 0, 0];
    let mut out = Vec::new();
    let mut display = composition.to_vec();
    display.extend([1, 0, 0, 0, 0, x0, x1, y0, y1]);
    segment(&mut out, 0, 0x16, &display);
    segment(&mut out, 0, 0x17, &[1, 0, x0, x1, y0, y1, 0, 8, 0, 8]);
    segment(&mut out, 0, 0x14, &[0, 0, 0, 16, 128, 128, 0, 1, 235, 128, 128, 255]);
    let mut object = vec![0, 0, 0, 0xc0, 0, 0, 44, 0, 8, 0, 8];
    for _ in 0..8 {
        object.extend([0, 0x88, 1, 0, 0]);
    }
    segment(&mut out, 0, 0x15, &object);
    segment(&mut out, 0, 0x80, &[]);
    let mut clear = composition.to_vec();
    clear.push(0);
    segment(&mut out, 270_000, 0x16, &clear);
    segment(&mut out, 270_000, 0x80, &[]);
    out
}

/// A dark-red left eye and dark-blue right eye side by side, `w`×`h` in all, 4 s, with an
/// optional subtitle file muxed in as stream 1.
async fn source(dir: &Path, w: u32, h: u32, subtitle: Option<&Path>) -> PathBuf {
    let path = dir.join("source.mkv");
    let eye = format!("{}x{h}", w / 2);
    let graph = format!(
        "color=c=0x800000:s={eye}:r=10:d=4[l];color=c=0x000080:s={eye}:r=10:d=4[r];[l][r]hstack,format=yuv420p[v]"
    );
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error", "-y", "-filter_complex", &graph]);
    if let Some(sub) = subtitle {
        cmd.arg("-i").arg(sub).args(["-map", "[v]", "-map", "0:s", "-c:s", "copy"]);
    } else {
        cmd.args(["-map", "[v]"]);
    }
    let out = cmd
        .args(["-c:v", "libx264", "-g", "10", "-threads", "1"])
        .arg(&path)
        .output()
        .await
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    path
}

struct Frame {
    width: u32,
    height: u32,
    sar: String,
    rgb: Vec<u8>,
}

impl Frame {
    fn pixel(&self, x: u32, y: u32) -> (u8, u8, u8) {
        let at = ((y * self.width + x) * 3) as usize;
        (self.rgb[at], self.rgb[at + 1], self.rgb[at + 2])
    }

    /// Columns holding a subtitle pixel: white or grey, where the red and blue eyes have no
    /// green at all.
    fn bright_columns(&self) -> Vec<u32> {
        (0..self.width).filter(|&x| (0..self.height).any(|y| self.pixel(x, y).1 > 100)).collect()
    }
}

/// Run the pipeline and decode the frame at 1 s of its first segment.
async fn run(dir: &Path, input: &Path, video: VideoOp, subtitle: SubtitleOp) -> Frame {
    run_on(Backend::Software, false, dir, input, video, subtitle).await
}

async fn run_on(
    backend: Backend,
    card_tonemap: bool,
    dir: &Path,
    input: &Path,
    video: VideoOp,
    subtitle: SubtitleOp,
) -> Frame {
    let out = Utf8PathBuf::from_path_buf(dir.join("hls")).unwrap();
    std::fs::create_dir_all(out.join("0")).unwrap();
    let pipeline = Pipeline {
        input: Utf8PathBuf::from_path_buf(input.to_path_buf()).unwrap(),
        start_ms: 0,
        video,
        audio: AudioOp::None,
        subtitle,
        backend,
        output: HlsOutput {
            dir: out.clone(),
            segment_secs: 6,
            start_number: 0,
            renditions: vec![Rendition { name: "0".into(), width: None, max_bitrate: 500_000 }],
        },
    };
    // Not every FFmpeg has the card's own tone mapping.
    let caps = FfmpegCaps { cuda_tonemap: false, card_tonemap, ..FfmpegCaps::default() };
    let args = build_args(&pipeline, &caps).unwrap();
    let result = tokio::process::Command::new("ffmpeg").args(&args).output().await.unwrap();
    assert!(result.status.success(), "{args:?}\n{}", String::from_utf8_lossy(&result.stderr));
    let mut bytes = std::fs::read(out.join("0/init.mp4")).unwrap();
    bytes.extend(std::fs::read(out.join("0/0.m4s")).unwrap());
    let joined = dir.join("encoded.mp4");
    std::fs::write(&joined, bytes).unwrap();
    let probe = tokio::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_streams", "-of", "json"])
        .arg(&joined)
        .output()
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let stream = &json["streams"][0];
    let (width, height) =
        (stream["width"].as_u64().unwrap() as u32, stream["height"].as_u64().unwrap() as u32);
    let sar = stream["sample_aspect_ratio"].as_str().unwrap_or("1:1").to_owned();
    let decoded = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-ss", "1", "-i"])
        .arg(&joined)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .await
        .unwrap();
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    Frame { width, height, sar, rgb: decoded.stdout }
}

fn encode(width: Option<u32>, height: Option<u32>, eyes: Option<Eyes>) -> VideoOp {
    VideoOp::Encode {
        codec: VideoCodec::H264,
        width,
        max_bitrate: 500_000,
        max_frame_rate: None,
        bounds: None,
        height,
        eyes,
        deinterlace: false,
        tonemap: false,
    }
}

fn is_red((r, g, b): (u8, u8, u8)) -> bool {
    r > 90 && g < 40 && b < 40
}

fn is_blue((r, g, b): (u8, u8, u8)) -> bool {
    b > 90 && r < 40 && g < 40
}

#[tokio::test]
async fn a_full_side_by_side_picture_is_squeezed_to_half_with_square_pixels() {
    let dir = tempfile::tempdir().unwrap();
    // Full SBS: two 320×180 (16:9) eyes. Shrunk to 320 px wide it would be 320×90 (each eye
    // 160×90); squeezed to half SBS it is 320×180 (each eye 160×180, shown as 320×180).
    let input = source(dir.path(), 640, 180, None).await;
    let eyes = Eyes { packing: Packing::SideBySide, half: true, source: Some((640, 180)) };
    let frame =
        run(dir.path(), &input, encode(Some(320), Some(180), Some(eyes)), SubtitleOp::None).await;
    assert_eq!((frame.width, frame.height, frame.sar.as_str()), (320, 180, "1:1"));
    assert!(is_red(frame.pixel(80, 90)), "{:?}", frame.pixel(80, 90));
    assert!(is_blue(frame.pixel(240, 90)), "{:?}", frame.pixel(240, 90));
}

#[tokio::test]
async fn text_subtitles_are_burned_into_both_eyes() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("lines.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:04,000\nIIIII\n").unwrap();
    // Half SBS 640×360: each eye 320×360, shown as 640×360.
    let input = source(dir.path(), 640, 360, Some(&srt)).await;
    let eyes = Eyes { packing: Packing::SideBySide, half: true, source: Some((640, 360)) };
    let frame =
        run(dir.path(), &input, encode(None, None, Some(eyes)), SubtitleOp::BurnText { index: 0 })
            .await;
    let columns = frame.bright_columns();
    let (left, right): (Vec<u32>, Vec<u32>) = columns.iter().partition(|&&x| x < 320);
    assert!(!left.is_empty() && !right.is_empty(), "text in both eyes: {columns:?}");
    // Centred in each eye, not across the middle.
    let centre = |xs: &[u32]| xs.iter().sum::<u32>() / xs.len() as u32;
    assert!(centre(&left).abs_diff(160) < 20, "left {left:?}");
    assert!(centre(&right).abs_diff(480) < 20, "right {right:?}");
    // Drawn stretched back, so each eye's text is half as wide as on a flat picture.
    let flat = run(dir.path(), &input, encode(None, None, None), SubtitleOp::BurnText { index: 0 })
        .await
        .bright_columns();
    let span = |xs: &[u32]| xs.last().unwrap() - xs.first().unwrap();
    assert!(span(&left) * 2 <= span(&flat) + 6, "eye {} flat {}", span(&left), span(&flat));
}

#[tokio::test]
async fn image_subtitles_are_laid_over_both_eyes() {
    let dir = tempfile::tempdir().unwrap();
    // A half-SBS 256×72 picture whose PGS canvas is the whole picture, with the square at x 60
    // as on a flat picture: in each 128 px eye it lands at x 30 (squeezed to 4 px).
    let sup = dir.path().join("caption.sup");
    std::fs::write(&sup, pgs_square(256, 72, 60, 40)).unwrap();
    let input = source(dir.path(), 256, 72, Some(&sup)).await;
    let eyes = Eyes { packing: Packing::SideBySide, half: true, source: Some((256, 72)) };
    let frame =
        run(dir.path(), &input, encode(None, None, Some(eyes)), SubtitleOp::BurnImage { index: 1 })
            .await;
    let columns = frame.bright_columns();
    assert!(columns.iter().any(|x| x.abs_diff(32) <= 4), "left eye: {columns:?}");
    assert!(columns.iter().any(|x| x.abs_diff(128 + 32) <= 4), "right eye: {columns:?}");
    assert!(!columns.iter().any(|x| x.abs_diff(64) <= 2), "not where a flat picture has it");
}

/// A 4K film with subtitles drawn for 1920×1080, and a film without the black bars its subtitles
/// were drawn for.
#[tokio::test]
async fn image_subtitles_fit_a_film_of_another_size() {
    for (film, canvas, at, x) in
        [((256, 144), (128, 72), (30, 40), 68), ((256, 108), (256, 144), (60, 130), 64)]
    {
        let dir = tempfile::tempdir().unwrap();
        let sup = dir.path().join("caption.sup");
        std::fs::write(&sup, pgs_square(canvas.0, canvas.1, at.0, at.1)).unwrap();
        let input = source(dir.path(), film.0, film.1, Some(&sup)).await;
        let burn = SubtitleOp::BurnImage { index: 1 };
        let columns =
            run(dir.path(), &input, encode(None, None, None), burn).await.bright_columns();
        assert!(columns.iter().any(|c| c.abs_diff(x) <= 4), "{film:?}: {columns:?}");
        assert!(columns.iter().all(|c| c.abs_diff(x) <= 12), "{film:?}: {columns:?}");
    }
}

/// The graphics card keeps the picture in its own memory, and the subtitle is laid on outside it.
/// Only where there is an NVIDIA card.
#[tokio::test]
async fn image_subtitles_are_laid_over_a_picture_from_an_nvidia_card() {
    let works = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=256x144:d=0.1"])
        .args(["-vf", "hwupload_cuda", "-c:v", "h264_nvenc", "-f", "null", "-"])
        .output()
        .await
        .unwrap();
    if !works.status.success() {
        eprintln!("no NVIDIA card here: not tried");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let sup = dir.path().join("caption.sup");
    std::fs::write(&sup, pgs_square(256, 144, 60, 40)).unwrap();
    let input = source(dir.path(), 256, 144, Some(&sup)).await;
    let hdr = dir.path().join("hdr.mkv");
    let made = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(&input)
        .args(["-map", "0", "-c:s", "copy", "-c:v", "libx265", "-pix_fmt", "yuv420p10le"])
        .args([
            "-x265-params",
            "log-level=none:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
        ])
        .arg(&hdr)
        .output()
        .await
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let plain = || encode(None, None, None);
    let changed = |change: fn(&mut bool, &mut bool, &mut Option<(u32, u32)>)| {
        let mut video = plain();
        if let VideoOp::Encode { deinterlace, tonemap, bounds, .. } = &mut video {
            change(deinterlace, tonemap, bounds);
        }
        video
    };
    for video in [
        plain(),
        encode(Some(256), None, None),
        changed(|deinterlace, _, _| *deinterlace = true),
        changed(|_, tonemap, _| *tonemap = true),
        changed(|_, tonemap, bounds| (*tonemap, *bounds) = (true, Some((256, 144)))),
        changed(|_, _, bounds| *bounds = Some((256, 144))),
    ] {
        let burn = SubtitleOp::BurnImage { index: 1 };
        let what = format!("{video:?}");
        let film =
            if matches!(video, VideoOp::Encode { tonemap: true, .. }) { &hdr } else { &input };
        let on_card = mbl_transcode::card_tonemap_works(Path::new("ffmpeg"));
        for on_card in [false, on_card] {
            let (video, burn) = (video.clone(), burn.clone());
            let frame = run_on(Backend::Nvenc, on_card, dir.path(), film, video, burn).await;
            let columns = frame.bright_columns();
            assert!(columns.iter().any(|x| x.abs_diff(64) <= 4), "{what}: {columns:?}");
            assert!(columns.iter().all(|x| x.abs_diff(64) <= 8), "only there, {what}: {columns:?}");
        }
    }
}

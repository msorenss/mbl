#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::process::Stdio;

use camino::Utf8PathBuf;
use mbl_core::StreamKind;
use mbl_transcode::{
    AudioCodec, AudioOp, Backend, FfmpegCaps, HlsOutput, Pipeline, Rendition, SubtitleOp,
    VideoCodec, VideoOp, build_args,
};

fn default_output() -> HlsOutput {
    HlsOutput {
        dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-01"),
        segment_secs: 6,
        start_number: 0,
        renditions: vec![Rendition {
            name: "0".to_owned(),
            width: Some(1920),
            max_bitrate: 8_000_000,
        }],
    }
}

fn args_to_strings(p: &Pipeline, caps: &FfmpegCaps) -> Vec<String> {
    build_args(p, caps).unwrap().into_iter().map(|s| s.into_string().unwrap()).collect()
}

struct PipelineCase {
    name: &'static str,
    pipeline: Pipeline,
    caps: FfmpegCaps,
}

fn twenty_two_pipeline_cases() -> Vec<PipelineCase> {
    let caps = FfmpegCaps::default();
    vec![
        PipelineCase {
            name: "01_remux_copy_video_copy_audio",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Heat (1995)/Heat (1995).mkv"),
                start_ms: 0,
                video: VideoOp::Copy,
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "02_remux_copy_video_transcode_aac_stereo",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/TrueHD (2022).mkv"),
                start_ms: 0,
                video: VideoOp::Copy,
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 256_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "03_remux_copy_video_transcode_ac3_5_1",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Atmos (2023).mkv"),
                start_ms: 0,
                video: VideoOp::Copy,
                audio: AudioOp::Encode {
                    index: 2,
                    codec: AudioCodec::Ac3,
                    channels: 6,
                    bitrate: 640_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "04_remux_copy_video_transcode_opus",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Concert (2021).mkv"),
                start_ms: 0,
                video: VideoOp::Copy,
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Opus,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "05_sw_h264_1080p_copy_audio",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/HEVC_Main10 (2020).mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: None,
                    max_bitrate: 8_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "06_sw_h264_scale_720p_aac",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/4K_Remux (2024).mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 4_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "07_sw_h264_scale_480p_low_bitrate",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/TV/Show/Season 01/Show - S01E01.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(854),
                    max_bitrate: 1_500_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 128_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "08_sw_h264_deinterlace_yadif",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/TV/Broadcast_1080i.ts"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: None,
                    max_bitrate: 6_000_000,
                    deinterlace: true,
                    tonemap: false,
                },
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "09_sw_h264_deinterlace_and_scale_720p",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/TV/Broadcast_1080i.ts"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 3_500_000,
                    deinterlace: true,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "10_sw_h264_burn_text_subtitle_simple",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Anime/Episode_01.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: None,
                    max_bitrate: 8_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::BurnText { index: 0 },
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "11_sw_h264_burn_text_subtitle_special_chars_path",
            pipeline: Pipeline {
                input: Utf8PathBuf::from(
                    "/media/Movies/Mission: Impossible [2023]/Part 1, 'Director's Cut';Final.mkv",
                ),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1920),
                    max_bitrate: 8_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::BurnText { index: 2 },
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "12_sw_h264_burn_text_subtitle_windows_drive_path",
            pipeline: Pipeline {
                input: Utf8PathBuf::from(r"D:\Media\Movies\Blade Runner 2049 [4K]\Movie: IMAX.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1920),
                    max_bitrate: 10_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 256_000,
                },
                subtitle: SubtitleOp::BurnText { index: 0 },
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "13_sw_h264_burn_image_subtitle_pgs",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Bluray_Rip (2019).mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: None,
                    max_bitrate: 10_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::BurnImage { index: 3 },
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "14_sw_h264_burn_image_subtitle_deinterlace_and_scale",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/DVD_Interlaced.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 4_000_000,
                    deinterlace: true,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::BurnImage { index: 2 },
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "15_seek_restart_segment_20_copyts",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Heat (1995)/Heat (1995).mkv"),
                start_ms: 120_000,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1920),
                    max_bitrate: 8_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 256_000,
                },
                subtitle: SubtitleOp::None,
                output: HlsOutput {
                    dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-seek"),
                    segment_secs: 6,
                    start_number: 20,
                    renditions: vec![Rendition {
                        name: "0".to_owned(),
                        width: Some(1920),
                        max_bitrate: 8_000_000,
                    }],
                },
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "16_seek_fractional_ms_remux",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/FastStart.mkv"),
                start_ms: 45_250,
                video: VideoOp::Copy,
                audio: AudioOp::Copy { index: 1 },
                subtitle: SubtitleOp::None,
                output: HlsOutput {
                    dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-remux-seek"),
                    segment_secs: 3,
                    start_number: 15,
                    renditions: vec![],
                },
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "17_pi_3s_segments_superfast_threads_4",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Indie (2022).mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 3_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 160_000,
                },
                subtitle: SubtitleOp::None,
                output: HlsOutput {
                    dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-pi"),
                    segment_secs: 3,
                    start_number: 0,
                    renditions: vec![Rendition {
                        name: "720p".to_owned(),
                        width: Some(1280),
                        max_bitrate: 3_000_000,
                    }],
                },
                backend: Backend::Software,
            },
            caps: FfmpegCaps {
                preset: "superfast".to_owned(),
                crf: 23,
                threads: Some(4),
                ..Default::default()
            },
        },
        PipelineCase {
            name: "18_sw_hevc_hvc1_encode",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Source.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::Hevc,
                    width: Some(1920),
                    max_bitrate: 5_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 256_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "19_sw_av1_encode",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Movies/Source.mkv"),
                start_ms: 0,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::Av1,
                    width: Some(1280),
                    max_bitrate: 2_500_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Opus,
                    channels: 2,
                    bitrate: 160_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "20_audio_only_hls_opus",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/Music/Artist/Album/01 - Track.flac"),
                start_ms: 0,
                video: VideoOp::None,
                audio: AudioOp::Encode {
                    index: 0,
                    codec: AudioCodec::Opus,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::None,
                output: default_output(),
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "21_remote_http_worker_source_url",
            pipeline: Pipeline {
                input: Utf8PathBuf::from(
                    "http://127.0.0.1:8420/api/v1/stream/direct/42?token=signed",
                ),
                start_ms: 18_000,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 4_000_000,
                    deinterlace: false,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::None,
                output: HlsOutput {
                    dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-worker"),
                    segment_secs: 6,
                    start_number: 3,
                    renditions: vec![],
                },
                backend: Backend::Software,
            },
            caps: caps.clone(),
        },
        PipelineCase {
            name: "22_deinterlace_burn_text_and_scale_720p",
            pipeline: Pipeline {
                input: Utf8PathBuf::from("/media/TV/Classic [1998]/Episode: 01.mkv"),
                start_ms: 6_000,
                video: VideoOp::Encode {
                    bounds: None,
                    height: None,
                    eyes: None,
                    max_frame_rate: None,
                    codec: VideoCodec::H264,
                    width: Some(1280),
                    max_bitrate: 3_500_000,
                    deinterlace: true,
                    tonemap: false,
                },
                audio: AudioOp::Encode {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 2,
                    bitrate: 192_000,
                },
                subtitle: SubtitleOp::BurnText { index: 0 },
                output: HlsOutput {
                    dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-classic"),
                    segment_secs: 6,
                    start_number: 1,
                    renditions: vec![Rendition {
                        name: "0".to_owned(),
                        width: Some(1280),
                        max_bitrate: 3_500_000,
                    }],
                },
                backend: Backend::Software,
            },
            caps,
        },
    ]
}

#[test]
fn snapshot_twenty_two_pipelines() {
    let cases = twenty_two_pipeline_cases();
    assert!(cases.len() >= 20);
    let rendered: Vec<(&str, Vec<String>)> =
        cases.iter().map(|c| (c.name, args_to_strings(&c.pipeline, &c.caps))).collect();
    insta::assert_debug_snapshot!("pipeline_args_matrix", rendered);
}

#[test]
fn rejects_invalid_pipeline_combinations() {
    let caps = FfmpegCaps::default();

    // Subtitle burn-in with VideoOp::Copy is invalid.
    let bad_burn = Pipeline {
        input: Utf8PathBuf::from("/media/Movie.mkv"),
        start_ms: 0,
        video: VideoOp::Copy,
        audio: AudioOp::Copy { index: 1 },
        subtitle: SubtitleOp::BurnText { index: 0 },
        output: default_output(),
        backend: Backend::Software,
    };
    assert!(build_args(&bad_burn, &caps).is_err());
    // The ABR graph must reject burn-in until it can actually render it on every branch.
    let mut abr_burn = bad_burn.clone();
    abr_burn.video = VideoOp::Encode {
        bounds: None,
        height: None,
        eyes: None,
        max_frame_rate: None,
        codec: VideoCodec::H264,
        width: Some(320),
        max_bitrate: 800_000,
        deinterlace: false,
        tonemap: false,
    };
    abr_burn.backend = Backend::Vaapi;
    abr_burn.output.renditions.push(Rendition {
        name: "1".into(),
        width: Some(320),
        max_bitrate: 800_000,
    });
    assert!(build_args(&abr_burn, &caps).is_err());

    // Tone mapping on Pi profile (PiDrmDecode or V4l2m2m) is rejected (M4.10).
    let bad_pi_tonemap = Pipeline {
        input: Utf8PathBuf::from("/media/Movie_HDR.mkv"),
        start_ms: 0,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: None,
            max_bitrate: 8_000_000,
            deinterlace: false,
            tonemap: true,
        },
        audio: AudioOp::Copy { index: 1 },
        subtitle: SubtitleOp::None,
        output: default_output(),
        backend: Backend::PiDrmDecode,
    };
    assert!(build_args(&bad_pi_tonemap, &caps).is_err());

    // Multi-rendition ABR ladder on Pi or Software backend is rejected (M4.13).
    let bad_abr_pi = Pipeline {
        input: Utf8PathBuf::from("/media/Movie.mkv"),
        start_ms: 0,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(1920),
            max_bitrate: 8_000_000,
            deinterlace: false,
            tonemap: false,
        },
        audio: AudioOp::Copy { index: 1 },
        subtitle: SubtitleOp::None,
        output: HlsOutput {
            dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-abr"),
            segment_secs: 6,
            start_number: 0,
            renditions: vec![
                Rendition { name: "0".to_owned(), width: Some(1920), max_bitrate: 8_000_000 },
                Rendition { name: "1".to_owned(), width: Some(1280), max_bitrate: 4_000_000 },
            ],
        },
        backend: Backend::PiDrmDecode,
    };
    assert!(build_args(&bad_abr_pi, &caps).is_err());

    // Zero segment_secs rejected.
    let mut bad_seg = bad_burn.clone();
    bad_seg.subtitle = SubtitleOp::None;
    bad_seg.output.segment_secs = 0;
    assert!(build_args(&bad_seg, &caps).is_err());
}

#[test]
fn hardware_backends_tonemap_and_abr_ladder_args() {
    let caps = FfmpegCaps::default();

    // M4.4 + M4.10: VAAPI with HDR tone-mapping and HEVC encode
    let vaapi_hdr = Pipeline {
        input: Utf8PathBuf::from("/media/Movies/HDR10.mkv"),
        start_ms: 0,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::Hevc,
            width: Some(1920),
            max_bitrate: 8_000_000,
            deinterlace: false,
            tonemap: true,
        },
        audio: AudioOp::Copy { index: 1 },
        subtitle: SubtitleOp::None,
        output: default_output(),
        backend: Backend::Vaapi,
    };
    let vaapi_args = args_to_strings(&vaapi_hdr, &caps);
    assert!(vaapi_args.windows(2).any(|w| w == ["-hwaccel", "vaapi"]));
    assert!(vaapi_args.windows(2).any(|w| w == ["-c:v", "hevc_vaapi"]));
    assert!(vaapi_args.iter().any(|a| a.contains("tonemap_vaapi") && a.contains("scale_vaapi")));

    // M4.5 + M4.10: QSV with deinterlace + tone-mapping + low_power=1
    let qsv = Pipeline {
        backend: Backend::Qsv,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(1280),
            max_bitrate: 4_000_000,
            deinterlace: true,
            tonemap: true,
        },
        ..vaapi_hdr.clone()
    };
    let qsv_args = args_to_strings(&qsv, &caps);
    assert!(qsv_args.windows(2).any(|w| w == ["-hwaccel", "qsv"]));
    assert!(qsv_args.windows(2).any(|w| w == ["-c:v", "h264_qsv"]));
    assert!(qsv_args.windows(2).any(|w| w == ["-forced_idr", "1"]));
    assert!(qsv_args.windows(2).any(|w| w == ["-low_power", "1"]));
    assert!(
        qsv_args
            .iter()
            .any(|a| a.contains("vpp_qsv=deinterlace=2:tonemap=1:w=1280:h=-2:format=nv12"))
    );

    // M4.6 + M4.10: NVENC with yadif_cuda + tonemap_cuda + scale_cuda + av1_nvenc
    let nvenc = Pipeline {
        backend: Backend::Nvenc,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::Av1,
            width: Some(1920),
            max_bitrate: 6_000_000,
            deinterlace: true,
            tonemap: true,
        },
        ..vaapi_hdr.clone()
    };
    let nvenc_args = args_to_strings(&nvenc, &caps);
    assert!(nvenc_args.windows(2).any(|w| w == ["-hwaccel", "cuda"]));
    assert!(nvenc_args.windows(2).any(|w| w == ["-c:v", "av1_nvenc"]));
    // Segments are only cut at forced keyframes that are IDR frames.
    assert!(nvenc_args.windows(2).any(|w| w == ["-forced-idr", "1"]));
    assert!(nvenc_args.iter().any(|a| a.contains("yadif_cuda")
        && a.contains("tonemap_cuda")
        && a.contains("scale_cuda")));

    // FFmpeg without tonemap_cuda (Gyan's essentials build on Windows): scale on the card,
    // tone map with zscale on the processor, upload again for NVENC.
    let no_cuda_tonemap = FfmpegCaps { cuda_tonemap: false, ..caps.clone() };
    let zscale_args = args_to_strings(&nvenc, &no_cuda_tonemap);
    let vf = zscale_args.iter().find(|a| a.contains("zscale")).expect("zscale tone map");
    assert!(!vf.contains("tonemap_cuda"), "{vf}");
    assert!(
        vf.contains("yadif_cuda=mode=send_frame:parity=auto:deint=all,scale_cuda=w=1920:h=-2,hwdownload,format=p010le,zscale=t=linear"),
        "{vf}"
    );
    assert!(vf.ends_with("format=nv12,hwupload_cuda"), "{vf}");
    assert!(zscale_args.windows(2).any(|w| w == ["-c:v", "av1_nvenc"]));
    // A 4K film is made smaller first: in full size it is slower than it is watched. With
    // libplacebo the card tone maps too.
    let mut film = nvenc.clone();
    if let VideoOp::Encode { width, .. } = &mut film.video {
        *width = None;
    }
    let small = r"scale_cuda=w=min(1920\,iw):h=-2,hwdownload,format=p010le";
    let args = args_to_strings(&film, &no_cuda_tonemap);
    assert!(args.iter().any(|a| a.contains(&format!("{small},zscale"))), "{args:?}");
    let card = FfmpegCaps { card_tonemap: true, ..no_cuda_tonemap.clone() };
    let args = args_to_strings(&film, &card);
    assert!(args.iter().any(|a| a.contains(&format!("{small},libplacebo="))));
    // The ABR ladder tone maps once before the split.
    let ladder = Pipeline {
        output: HlsOutput {
            renditions: vec![
                Rendition { name: "1080p".into(), width: Some(1920), max_bitrate: 6_000_000 },
                Rendition { name: "720p".into(), width: Some(1280), max_bitrate: 3_000_000 },
            ],
            ..nvenc.output.clone()
        },
        ..nvenc.clone()
    };
    let ladder_args = args_to_strings(&ladder, &no_cuda_tonemap);
    let graph = ladder_args.iter().find(|a| a.contains("split=2")).expect("ladder graph");
    assert!(
        graph.contains("hwdownload,format=p010le,zscale")
            && graph.contains("hwupload_cuda,split=2"),
        "{graph}"
    );

    // M4.7: Pi 4 V4L2M2M and Pi 5 DRM decode + libx264 software encode
    let pi4 = Pipeline {
        backend: Backend::V4l2m2m,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(1280),
            max_bitrate: 4_000_000,
            deinterlace: false,
            tonemap: false,
        },
        ..vaapi_hdr.clone()
    };
    let pi4_args = args_to_strings(&pi4, &caps);
    assert!(pi4_args.windows(2).any(|w| w == ["-c:v", "h264_v4l2m2m"]));

    let pi5 = Pipeline { backend: Backend::PiDrmDecode, ..pi4.clone() };
    let pi5_args = args_to_strings(&pi5, &caps);
    assert!(pi5_args.windows(2).any(|w| w == ["-hwaccel", "drm"]));
    assert!(pi5_args.windows(2).any(|w| w == ["-c:v", "libx264"]));

    // HEVC sources on a Pi 5: DRM frames downloaded as 8-bit NV12, then a bilinear scale.
    let pi5_hevc = Pipeline { backend: Backend::PiDrmHevc, ..pi4.clone() };
    let pi5_hevc_args = args_to_strings(&pi5_hevc, &caps);
    assert!(pi5_hevc_args.windows(2).any(|w| w == ["-hwaccel_output_format", "drm_prime"]));
    assert!(pi5_hevc_args.windows(2).any(|w| w == ["-c:v", "libx264"]));
    assert!(pi5_hevc_args.iter().any(|a| a.starts_with("hwdownload,format=nv12,")
        && a.contains("scale=w=1280:h=-2:flags=bilinear")));
    let hevc_tonemap = Pipeline {
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(1280),
            max_bitrate: 4_000_000,
            deinterlace: false,
            tonemap: true,
        },
        ..pi5_hevc.clone()
    };
    assert!(build_args(&hevc_tonemap, &caps).is_err());

    // M4.8: Windows D3D11VA + AMF
    let amf = Pipeline { backend: Backend::D3d11Amf, ..pi4.clone() };
    let amf_args = args_to_strings(&amf, &caps);
    assert!(amf_args.windows(2).any(|w| w == ["-hwaccel", "d3d11va"]));
    assert!(amf_args.windows(2).any(|w| w == ["-c:v", "h264_amf"]));
    assert!(amf_args.windows(2).any(|w| w == ["-forced_idr", "1"]));

    // M4.13: Multi-rendition GPU ABR ladder with split=3
    let abr = Pipeline {
        input: Utf8PathBuf::from("/media/Movies/4K_Source.mkv"),
        start_ms: 0,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(1920),
            max_bitrate: 8_000_000,
            deinterlace: false,
            tonemap: false,
        },
        audio: AudioOp::Encode { index: 1, codec: AudioCodec::Aac, channels: 2, bitrate: 192_000 },
        subtitle: SubtitleOp::None,
        output: HlsOutput {
            dir: Utf8PathBuf::from("/var/lib/mbl/transcode/sess-abr"),
            segment_secs: 6,
            start_number: 0,
            renditions: vec![
                Rendition { name: "0".to_owned(), width: Some(1920), max_bitrate: 8_000_000 },
                Rendition { name: "1".to_owned(), width: Some(1280), max_bitrate: 4_000_000 },
                Rendition { name: "2".to_owned(), width: Some(854), max_bitrate: 1_500_000 },
            ],
        },
        backend: Backend::Vaapi,
    };
    let abr_args = args_to_strings(&abr, &caps);
    assert!(abr_args.iter().any(|a| a.contains("[0:v:0]split=3[s0][s1][s2]")));
    assert!(abr_args.iter().any(|a| a.ends_with("/0/ffmpeg.m3u8")));
    assert!(abr_args.iter().any(|a| a.ends_with("/1/ffmpeg.m3u8")));
    assert!(abr_args.iter().any(|a| a.ends_with("/2/ffmpeg.m3u8")));
}

#[tokio::test]
async fn transcodes_10s_test_media_to_fmp4_hls_and_verifies_with_ffprobe() {
    let Ok(tools) = mbl_probe::FfTools::locate("", "").await else {
        eprintln!("skipping: ffmpeg/ffprobe not found on PATH");
        return;
    };

    let tmp = tempfile::tempdir().unwrap();
    let input_path = tmp.path().join("source_10s.mkv");

    // Generate a 10-second synthetic MKV (MPEG-4 Part 2 video + FLAC audio) so both video and
    // audio are genuinely transcoded to H.264 + AAC in fMP4 HLS segments.
    let gen_status = tokio::process::Command::new(&tools.ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=10:size=640x360:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=10",
            "-c:v",
            "mpeg4",
            "-q:v",
            "5",
            "-c:a",
            "flac",
            input_path.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .status()
        .await
        .unwrap();
    assert!(gen_status.success(), "failed to generate 10s synthetic input");

    let out_dir = tmp.path().join("hls_out");
    let rendition_dir = out_dir.join("0");
    std::fs::create_dir_all(&rendition_dir).unwrap();

    let pipeline = Pipeline {
        input: Utf8PathBuf::from_path_buf(input_path).unwrap(),
        start_ms: 0,
        video: VideoOp::Encode {
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: None,
            codec: VideoCodec::H264,
            width: Some(320),
            max_bitrate: 800_000,
            deinterlace: false,
            tonemap: false,
        },
        audio: AudioOp::Encode { index: 1, codec: AudioCodec::Aac, channels: 2, bitrate: 128_000 },
        subtitle: SubtitleOp::None,
        output: HlsOutput {
            dir: Utf8PathBuf::from_path_buf(out_dir).unwrap(),
            segment_secs: 2,
            start_number: 0,
            renditions: vec![Rendition {
                name: "0".to_owned(),
                width: Some(320),
                max_bitrate: 800_000,
            }],
        },
        backend: Backend::Software,
    };

    let caps = FfmpegCaps {
        preset: "ultrafast".to_owned(),
        crf: 28,
        threads: Some(2),
        ..Default::default()
    };
    let args = build_args(&pipeline, &caps).unwrap();

    let output = tokio::process::Command::new(&tools.ffmpeg)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "ffmpeg transcode failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Verify fMP4 init segment and media segments exist.
    assert!(rendition_dir.join("init.mp4").exists(), "init.mp4 must be written");
    assert!(rendition_dir.join("0.m4s").exists(), "0.m4s must be written");
    assert!(rendition_dir.join("4.m4s").exists(), "4.m4s must be written (5 x 2s = 10s)");

    // Probe the generated HLS playlist with ffprobe and verify codecs, dimensions, and duration.
    let playlist_path = rendition_dir.join("ffmpeg.m3u8");
    let probed = tools.probe(&playlist_path, std::time::Duration::from_secs(15)).await.unwrap();
    assert!(
        (9_500..=10_500).contains(&probed.duration_ms),
        "expected ~10000ms duration, got {}",
        probed.duration_ms
    );

    let video = probed.streams.iter().find(|s| s.kind == StreamKind::Video).unwrap();
    assert_eq!(video.codec, "h264");
    assert_eq!(video.width, Some(320));
    assert_eq!(video.height, Some(180));

    let audio = probed.streams.iter().find(|s| s.kind == StreamKind::Audio).unwrap();
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.channels, Some(2));

    // Both variants must offer the same segment boundaries so the browser can
    // switch quality without moving its playhead. Exercise a non-zero start.
    let mut adaptive = pipeline;
    if let VideoOp::Encode { bounds, .. } = &mut adaptive.video {
        *bounds = Some((320, 180));
    }
    adaptive.start_ms = 2_000;
    adaptive.output.start_number = 1;
    adaptive.output.dir = Utf8PathBuf::from_path_buf(tmp.path().join("adaptive")).unwrap();
    adaptive.output.renditions.push(Rendition {
        name: "1".to_owned(),
        width: Some(160),
        max_bitrate: 250_000,
    });
    for name in ["0", "1"] {
        std::fs::create_dir_all(adaptive.output.dir.join(name)).unwrap();
    }
    let output = tokio::process::Command::new(&tools.ffmpeg)
        .args(build_args(&adaptive, &caps).unwrap())
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut previous_segments = None;
    for (name, width) in [("0", 320), ("1", 160)] {
        let playlist = adaptive.output.dir.join(name).join("ffmpeg.m3u8");
        let contents = std::fs::read_to_string(&playlist).unwrap();
        let segments = contents
            .lines()
            .filter(|line| line.starts_with("#EXTINF:") || line.ends_with(".m4s"))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(segments.len(), 8, "{contents}");
        if let Some(expected) = previous_segments.replace(segments.clone()) {
            assert_eq!(segments, expected);
        }
        let probed =
            tools.probe(playlist.as_std_path(), std::time::Duration::from_secs(15)).await.unwrap();
        assert_eq!(probed.primary_video().unwrap().width, Some(width));
    }
}

#[tokio::test]
async fn signed_audio_sync_preserves_video_timeline_including_seek() {
    let Ok(tools) = mbl_probe::FfTools::locate("", "").await else {
        eprintln!("skipping: ffmpeg/ffprobe not found on PATH");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("pulse.mkv");
    let source = tokio::process::Command::new(&tools.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=64x64:r=24:d=6",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=if(between(t\\,3\\,3.1)\\,0.8*sin(2*PI*1000*t)\\,0):s=48000:d=6",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "24",
            "-c:a",
            "flac",
        ])
        .arg(&input)
        .output()
        .await
        .unwrap();
    assert!(source.status.success(), "{}", String::from_utf8_lossy(&source.stderr));
    for start_ms in [0, 2000] {
        for offset_ms in [-250, 250] {
            let dir = tmp.path().join(format!("{start_ms}_{offset_ms}"));
            std::fs::create_dir_all(dir.join("0")).unwrap();
            let pipeline = Pipeline {
                input: Utf8PathBuf::from_path_buf(input.clone()).unwrap(),
                start_ms,
                video: VideoOp::Copy,
                audio: AudioOp::EncodeShifted {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 1,
                    bitrate: 128_000,
                    offset_ms,
                },
                subtitle: SubtitleOp::None,
                output: HlsOutput {
                    dir: Utf8PathBuf::from_path_buf(dir.clone()).unwrap(),
                    segment_secs: 2,
                    start_number: 0,
                    renditions: vec![Rendition {
                        name: "0".into(),
                        width: Some(64),
                        max_bitrate: 200_000,
                    }],
                },
                backend: Backend::Software,
            };
            let output = tokio::process::Command::new(&tools.ffmpeg)
                .args(build_args(&pipeline, &FfmpegCaps::default()).unwrap())
                .output()
                .await
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let decoded = tokio::process::Command::new(&tools.ffmpeg)
                .args(["-nostdin", "-v", "error", "-copyts", "-i"])
                .arg(dir.join("0/ffmpeg.m3u8"))
                .args([
                    "-map",
                    "0:a:0",
                    "-af",
                    "aresample=async=1:first_pts=0",
                    "-ac",
                    "1",
                    "-ar",
                    "48000",
                    "-f",
                    "f32le",
                    "pipe:1",
                ])
                .output()
                .await
                .unwrap();
            assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
            let pulse = decoded
                .stdout
                .as_chunks::<4>()
                .0
                .iter()
                .position(|bytes| f32::from_le_bytes(*bytes).abs() > 0.2)
                .expect("audio pulse was lost") as f64
                / 48_000.0;
            let expected = 3.0 + offset_ms as f64 / 1000.0;
            assert!(
                (pulse - expected).abs() < 0.08,
                "start={start_ms} offset={offset_ms}: pulse at {pulse}s, expected {expected}s"
            );
            // Invalid values must be rejected before launching FFmpeg.
            let invalid = Pipeline {
                audio: AudioOp::EncodeShifted {
                    index: 1,
                    codec: AudioCodec::Aac,
                    channels: 1,
                    bitrate: 128_000,
                    offset_ms: 10001,
                },
                ..pipeline
            };
            assert!(build_args(&invalid, &FfmpegCaps::default()).is_err());
        }
    }
}

#[tokio::test]
async fn cast_frame_rate_limit_is_present_in_real_encoded_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.mp4");
    let status = tokio::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=128x72:rate=60:duration=1",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-y",
        ])
        .arg(&input)
        .status()
        .await
        .unwrap();
    assert!(status.success());
    let out = Utf8PathBuf::from_path_buf(dir.path().join("hls")).unwrap();
    std::fs::create_dir_all(out.join("0")).unwrap();
    let pipeline = Pipeline {
        input: Utf8PathBuf::from_path_buf(input).unwrap(),
        start_ms: 0,
        video: VideoOp::Encode {
            codec: VideoCodec::H264,
            width: Some(64),
            max_bitrate: 200_000,
            bounds: None,
            height: None,
            eyes: None,
            max_frame_rate: Some(30),
            deinterlace: false,
            tonemap: false,
        },
        audio: AudioOp::None,
        subtitle: SubtitleOp::None,
        backend: Backend::Software,
        output: HlsOutput {
            dir: out.clone(),
            segment_secs: 6,
            start_number: 0,
            renditions: vec![Rendition { name: "0".into(), width: Some(64), max_bitrate: 200_000 }],
        },
    };
    let args = build_args(&pipeline, &FfmpegCaps::default()).unwrap();
    let result = tokio::process::Command::new("ffmpeg").args(args).output().await.unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let mut bytes = std::fs::read(out.join("0/init.mp4")).unwrap();
    bytes.extend(std::fs::read(out.join("0/0.m4s")).unwrap());
    let combined = dir.path().join("encoded.mp4");
    std::fs::write(&combined, bytes).unwrap();
    let result = tokio::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
        .arg(combined)
        .output()
        .await
        .unwrap();
    assert!(result.status.success());
    let value = mbl_probe::parse_ffprobe_json(&result.stdout).unwrap();
    let video = value.primary_video().unwrap();
    assert_eq!(video.width, Some(64));
    assert_eq!(video.height, Some(36));
    assert_eq!(video.frame_rate, Some(30.0));
}

#[tokio::test]
async fn cast_bounds_normalize_anamorphic_and_rotated_video() {
    for (sar, rotation, expected_w, expected_h) in [("2/1", 0, 64, 18), ("1/1", 90, 26, 46)] {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("source.mp4");
        let output = tokio::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=size=128x72:rate=24:duration=1",
                "-vf",
                &format!("setsar={sar}"),
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-y",
            ])
            .arg(&original)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let input = dir.path().join("input.mp4");
        let mut turned = tokio::process::Command::new("ffmpeg")
            .args(["-v", "error", "-display_rotation", &rotation.to_string(), "-i"])
            .arg(&original)
            .args(["-c", "copy", "-y"])
            .arg(&input)
            .output()
            .await
            .unwrap();
        // FFmpeg 5.1 does not have the option, but still makes a rotation of the old tag.
        if String::from_utf8_lossy(&turned.stderr).contains("Unrecognized option") {
            turned = tokio::process::Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&original)
                .args(["-c", "copy", "-metadata:s:v:0", &format!("rotate={rotation}"), "-y"])
                .arg(&input)
                .output()
                .await
                .unwrap();
        }
        assert!(turned.status.success(), "{}", String::from_utf8_lossy(&turned.stderr));
        // Verify the fixture actually carries non-square pixels or rotation;
        // some FFmpeg versions silently ignore the old rotate metadata tag.
        let source_probe = tokio::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
            .arg(&input)
            .output()
            .await
            .unwrap();
        assert!(source_probe.status.success());
        let source_info = mbl_probe::parse_ffprobe_json(&source_probe.stdout).unwrap();
        assert_eq!(source_info.primary_video().unwrap().square_pixels_unrotated, Some(false));
        let out = Utf8PathBuf::from_path_buf(dir.path().join("hls")).unwrap();
        std::fs::create_dir_all(out.join("0")).unwrap();
        let p = Pipeline {
            input: Utf8PathBuf::from_path_buf(input).unwrap(),
            start_ms: 0,
            video: VideoOp::Encode {
                codec: VideoCodec::H264,
                width: Some(64),
                max_bitrate: 200_000,
                max_frame_rate: Some(30),
                bounds: Some((64, 48)),
                height: None,
                eyes: None,
                deinterlace: false,
                tonemap: false,
            },
            audio: AudioOp::None,
            subtitle: SubtitleOp::None,
            backend: Backend::Software,
            output: HlsOutput {
                dir: out.clone(),
                segment_secs: 6,
                start_number: 0,
                renditions: vec![Rendition {
                    name: "0".into(),
                    width: Some(64),
                    max_bitrate: 200_000,
                }],
            },
        };
        let result = tokio::process::Command::new("ffmpeg")
            .args(build_args(&p, &FfmpegCaps::default()).unwrap())
            .output()
            .await
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let mut data = std::fs::read(out.join("0/init.mp4")).unwrap();
        data.extend(std::fs::read(out.join("0/0.m4s")).unwrap());
        let combined = dir.path().join("combined.mp4");
        std::fs::write(&combined, data).unwrap();
        let result = tokio::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
            .arg(&combined)
            .output()
            .await
            .unwrap();
        let info = mbl_probe::parse_ffprobe_json(&result.stdout).unwrap();
        let v = info.primary_video().unwrap();
        assert_eq!((v.width, v.height), (Some(expected_w), Some(expected_h)));
        assert_eq!(v.square_pixels_unrotated, Some(true));
        let decoded = tokio::process::Command::new("ffmpeg")
            .args(["-v", "error", "-threads", "1", "-i"])
            .arg(combined)
            .args(["-f", "null", "-"])
            .output()
            .await
            .unwrap();
        assert!(decoded.status.success());

        let mut ladder = p.clone();
        ladder.output.dir = out.join("adaptive");
        ladder.output.renditions.push(Rendition {
            name: "1".into(),
            width: Some(32),
            max_bitrate: 100_000,
        });
        for name in ["0", "1"] {
            std::fs::create_dir_all(ladder.output.dir.join(name)).unwrap();
        }
        let result = tokio::process::Command::new("ffmpeg")
            .args(build_args(&ladder, &FfmpegCaps::default()).unwrap())
            .output()
            .await
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        for (name, max_w, max_h) in [("0", 64, 48), ("1", 32, 24)] {
            let result = tokio::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
                .arg(ladder.output.dir.join(name).join("ffmpeg.m3u8"))
                .output()
                .await
                .unwrap();
            assert!(result.status.success());
            let info = mbl_probe::parse_ffprobe_json(&result.stdout).unwrap();
            let video = info.primary_video().unwrap();
            assert!(video.width.unwrap() <= max_w);
            assert!(video.height.unwrap() <= max_h);
            assert_eq!(video.square_pixels_unrotated, Some(true));
        }
    }
}

/// Resuming in the middle of a GOP with copied video: the audio must start where the video does
/// (the keyframe before the position), or players run the sound ahead by up to a GOP.
#[tokio::test]
async fn resume_with_copied_video_keeps_audio_and_video_starting_together() {
    let Ok(tools) = mbl_probe::FfTools::locate("", "").await else {
        eprintln!("skipping: ffmpeg/ffprobe not found on PATH");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("gop.mkv");
    // Keyframes every 4 s; audio is a plain tone.
    let source = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x64:r=25:d=20"])
        .args(["-f", "lavfi", "-i", "sine=f=440:r=48000:d=20"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "100", "-keyint_min", "100"])
        .args(["-sc_threshold", "0", "-c:a", "flac"])
        .arg(&input)
        .output()
        .await
        .unwrap();
    assert!(source.status.success(), "{}", String::from_utf8_lossy(&source.stderr));

    let dir = tmp.path().join("out");
    std::fs::create_dir_all(dir.join("0")).unwrap();
    let pipeline = Pipeline {
        input: Utf8PathBuf::from_path_buf(input.clone()).unwrap(),
        // 2.5 s after the keyframe at 8 s.
        start_ms: 10_500,
        video: VideoOp::Copy,
        audio: AudioOp::Encode { index: 1, codec: AudioCodec::Aac, channels: 2, bitrate: 128_000 },
        subtitle: SubtitleOp::None,
        output: HlsOutput {
            dir: Utf8PathBuf::from_path_buf(dir.clone()).unwrap(),
            segment_secs: 4,
            start_number: 2,
            renditions: vec![Rendition { name: "0".into(), width: Some(64), max_bitrate: 200_000 }],
        },
        backend: Backend::Software,
    };
    let output = tokio::process::Command::new(&tools.ffmpeg)
        .args(build_args(&pipeline, &FfmpegCaps::default()).unwrap())
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let probe = tokio::process::Command::new(&tools.ffprobe)
        .args(["-v", "error", "-show_entries", "packet=stream_index,pts_time", "-of", "csv=p=0"])
        .arg(dir.join("0/ffmpeg.m3u8"))
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout);
    let first = |stream: &str| -> f64 {
        text.lines()
            .filter_map(|l| l.split_once(','))
            .find(|(s, _)| *s == stream)
            .and_then(|(_, t)| t.trim().parse().ok())
            .unwrap_or_else(|| panic!("no packets for stream {stream}: {text}"))
    };
    let (video, audio) = (first("0"), first("1"));
    assert!((video - 8.0).abs() < 0.05, "video should start at the keyframe, got {video}");
    assert!((audio - video).abs() < 0.1, "audio starts at {audio}, video at {video}");
}

#[test]
fn arm_boards_encode_with_a_faster_preset_and_others_keep_veryfast() {
    use mbl_platform::PlatformProfile;
    use mbl_transcode::SessionManagerConfig;
    for profile in [PlatformProfile::Pi5, PlatformProfile::Pi4, PlatformProfile::GenericArm] {
        let caps = FfmpegCaps::for_profile(profile);
        assert_eq!((caps.preset.as_str(), caps.crf), ("superfast", 23), "{profile:?}");
    }
    for profile in [PlatformProfile::X86Nvidia, PlatformProfile::X86Intel, PlatformProfile::Generic]
    {
        assert_eq!(FfmpegCaps::for_profile(profile), FfmpegCaps::default(), "{profile:?}");
    }
    let config = SessionManagerConfig::new(
        "ffmpeg".into(),
        Utf8PathBuf::from("/tmp/mbl-test"),
        PlatformProfile::Pi5,
    );
    assert_eq!(config.caps.preset, "superfast");
}

/// No card is needed to see that the picture leaves it before the subtitle is laid on.
#[test]
fn image_subtitles_are_laid_on_outside_the_graphics_card() {
    for (backend, download) in [
        (Backend::Nvenc, "hwdownload,format=yuv420p[v0];[v0]null[mbl_film];[0:3]"),
        (Backend::Qsv, "hwdownload,format=nv12[v0];[v0]null[mbl_film];[0:3]"),
        (Backend::Vaapi, "hwdownload,format=nv12[v0];[v0]null[mbl_film];[0:3]"),
    ] {
        let burn = Pipeline {
            input: Utf8PathBuf::from("/media/film.mkv"),
            start_ms: 0,
            video: VideoOp::Encode {
                bounds: None,
                height: None,
                eyes: None,
                max_frame_rate: None,
                codec: VideoCodec::H264,
                width: Some(1280),
                max_bitrate: 4_000_000,
                deinterlace: false,
                tonemap: false,
            },
            audio: AudioOp::None,
            subtitle: SubtitleOp::BurnImage { index: 3 },
            output: default_output(),
            backend,
        };
        let args = args_to_strings(&burn, &FfmpegCaps::default()).join(" ");
        assert!(args.contains(download), "{args}");
        // Made its final size on the card, before the subtitle.
        assert!(args.find("w=1280").unwrap() < args.find("hwdownload").unwrap(), "{args}");
        assert_eq!(args.matches("w=1280").count(), 1, "{args}");
    }
}

//! FFmpeg pipeline builder and transcode sessions.

pub mod args;
pub mod escape;
pub mod pipeline;
pub mod remote;
pub mod session;
#[cfg(windows)]
pub mod windows_throttle;

pub use args::{build_args, card_tonemap_works};
pub use escape::{escape_filter_path, unescape_filter_value, validate_filter_graph};
pub use pipeline::{
    AudioCodec, AudioOp, Backend, Eyes, FfmpegCaps, HlsOutput, Pipeline, Rendition, SubtitleOp,
    VideoCodec, VideoOp,
};
pub use remote::{
    RemoteAssignment, RemoteDispatcher, RemoteJobState, RemoteWorkerSummary, SourceSigner,
};
pub use session::{
    CreateSessionReq, DEFAULT_AHEAD_SEGMENTS, DEFAULT_INACTIVITY_TIMEOUT,
    DEFAULT_MAX_REMUX_SESSIONS, DEFAULT_SEGMENT_WAIT_TIMEOUT, HlsSession, SessionManager,
    SessionManagerConfig, VideoCapacity,
};

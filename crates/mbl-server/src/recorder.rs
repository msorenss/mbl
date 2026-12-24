//! Persistent DVR reservations executed by owned, cancellable FFmpeg children.
//!
//! A capture is copied, not encoded, into MPEG-TS, which can be read however it ends. MPEG-TS has
//! no place for some formats (FLAC, AV1, WebVTT): FFmpeg then writes them as
//! data nothing can read, with only a warning. The capture starts over as Matroska when that
//! warning comes, which it does before the first packet.
use mbl_core::{RecordingId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::{livetv, recordings};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

pub async fn run(
    db: Db,
    livetv: mbl_service::LiveTvService,
    playback: mbl_service::PlaybackService,
    ffmpeg: PathBuf,
    output: PathBuf,
    stop: CancellationToken,
) {
    if let Err(error) = recordings::recover_interrupted_recordings(&db, now_ms()).await {
        tracing::error!(%error, "DVR recovery failed");
        return;
    }
    if let Err(error) = tokio::fs::create_dir_all(&output).await {
        tracing::error!(%error, "DVR output directory unavailable");
        return;
    }
    let mut tasks = JoinSet::new();
    let mut background = JoinSet::new();
    // Recover old media in parallel with scheduling: a large archive must not
    // delay a due recording until its broadcast window has passed.
    let recovery = livetv.clone();
    let recovery_stop = stop.clone();
    background.spawn(async move {
        tokio::select! {
            _ = recovery_stop.cancelled() => {},
            _ = recovery.reconcile_recordings() => {},
        }
    });
    let maintenance = livetv.clone();
    let maintenance_stop = stop.clone();
    background.spawn(async move {
        let mut tick=tokio::time::interval(std::time::Duration::from_secs(15));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _=maintenance_stop.cancelled()=>break,
                _=tick.tick()=>{
                    tokio::select! {
                        _=maintenance_stop.cancelled()=>break,
                        result=playback.maintain_dvr(&maintenance)=>if let Err(error)=result {tracing::error!(%error,"DVR maintenance failed");},
                    }
                }
            }
        }
    });
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            Some(result) = background.join_next(), if !background.is_empty() => { if let Err(error) = result { tracing::error!(%error, "DVR background task failed"); } },
            Some(result) = tasks.join_next(), if !tasks.is_empty() => { if let Err(error) = result { tracing::error!(%error, "DVR task failed"); } },
            _ = tick.tick() => {
                match recordings::list_recordings(&db, Some("scheduled")).await {
                    Ok(rows) => for row in rows {
                        let now = now_ms();
                        if row.end_time <= now {
                            let _ = recordings::update_recording_status(&db, RecordingId(row.id), "failed", None, None, None, Some("Recording window missed")).await;
                        } else if row.start_time <= now && tasks.len() < 32 {
                            if let Err(error)=livetv.authorize_recording_job(&row).await {
                                let message=format!("Recording no longer authorized or source unavailable: {error}");
                                let _=recordings::update_recording_status(&db,RecordingId(row.id),"failed",None,None,None,Some(&message)).await;
                                continue;
                            }
                            match recordings::claim_recording(&db, RecordingId(row.id), now).await {
                                Ok(true) => { tasks.spawn(record(db.clone(), livetv.clone(), ffmpeg.clone(), output.clone(), row, stop.clone())); },
                                Ok(false) => {}, Err(error) => tracing::error!(%error, "DVR claim failed"),
                            }
                        }
                    },
                    Err(error) => tracing::error!(%error, "DVR schedule read failed"),
                }
            }
        }
    }
    // Each child observes stop, kills and reaps FFmpeg, and saves the terminal status.
    while tasks.join_next().await.is_some() {}
    while background.join_next().await.is_some() {}
}

async fn record(
    db: Db,
    livetv: mbl_service::LiveTvService,
    ffmpeg: PathBuf,
    output: PathBuf,
    row: recordings::RecordingRow,
    stop: CancellationToken,
) {
    let id = RecordingId(row.id);
    let mut path = output.join(format!("{}.ts", row.id));
    let mut cancelled = false;
    let mut tuner_lease = None;
    let result = async {
        livetv.authorize_recording_job(&row).await?;
        let byte_limit = tokio::select! {
            _=stop.cancelled()=>return Err(mbl_core::Error::Unavailable("Recording interrupted by server shutdown".into())),
            result=tokio::time::timeout(std::time::Duration::from_secs(2),livetv.recording_storage_limit())=>result.map_err(|_|mbl_core::Error::Unavailable("DVR storage check timed out".into()))??,
        };
        if row.end_time <= now_ms() {return Err(mbl_core::Error::Validation("Recording window ended before capture could start".into()));}
        let channel_id=row.channel_id.ok_or(mbl_core::Error::NotFound)?;
        tuner_lease = Some(livetv.reserve_recording(id, mbl_core::ChannelId(channel_id), row.end_time).await?);
        let channel = livetv::get_channel(&db, mbl_core::ChannelId(channel_id)).await?.ok_or(mbl_core::Error::NotFound)?;
        if !channel.stream_url.starts_with("http://") && !channel.stream_url.starts_with("https://") {
            return Err(mbl_core::Error::Validation("DVR requires an HTTP or HTTPS channel stream".into()));
        }
        let deadline = tokio::time::Instant::now().checked_add(std::time::Duration::from_millis(
            row.end_time.saturating_sub(now_ms()).max(0) as u64,
        )).ok_or_else(|| mbl_core::Error::Validation("Recording end is too far in the future".into()))?;
        let end = tokio::time::sleep_until(deadline);
        tokio::pin!(end);
        let mut container = Container::MpegTs;
        let mut capture = Capture::start(&ffmpeg, &channel.stream_url, &path, container, row.end_time - now_ms(), byte_limit)?;
        let mut may_be_unfit = true;
        let mut check = tokio::time::interval(std::time::Duration::from_secs(1));
        let mut last_policy_check=std::time::Instant::now();
        let mut source_failure = None;
        loop {
            let mut unfit = false;
            tokio::select! {
                told = &mut capture.unfit, if may_be_unfit => {
                    may_be_unfit = false;
                    unfit = told.is_ok();
                },
                status = capture.child.wait() => {
                    let status = status.map_err(mbl_core::Error::internal)?;
                    // A short source can end before its warning has been read.
                    if may_be_unfit {
                        may_be_unfit = false;
                        let told = tokio::time::timeout(std::time::Duration::from_secs(1), &mut capture.unfit);
                        unfit = matches!(told.await, Ok(Ok(())));
                    }
                    if !unfit {
                        if !status.success() {
                            let nothing = !tokio::fs::metadata(&path).await.is_ok_and(|m| m.len() > 0);
                            if nothing && container == Container::Matroska {
                                let _ = tokio::fs::remove_file(&path).await;
                                container = Container::MatroskaWithoutSubtitles;
                                capture = Capture::start(&ffmpeg, &channel.stream_url, &path, container, row.end_time - now_ms(), byte_limit)?;
                                continue;
                            }
                            source_failure = Some(format!("FFmpeg exited with {status}"));
                        }
                        break;
                    }
                },
                _ = stop.cancelled() => { capture.kill().await; return Err(mbl_core::Error::Unavailable("Recording interrupted by server shutdown".into())); },
                // Media timestamps alone cannot bound a stalled real-time source.
                // Stop at the approved wall-clock end; probing decides completeness.
                _ = &mut end => { capture.finish().await; break; },
                _ = check.tick() => {
                    let policy_due=last_policy_check.elapsed()>=std::time::Duration::from_secs(5);
                    let inspected=tokio::select! {
                        _=stop.cancelled()=> {capture.kill().await;return Err(mbl_core::Error::Unavailable("Recording interrupted by server shutdown".into()));},
                        _=&mut end=> {capture.finish().await;break;},
                        result=tokio::time::timeout(std::time::Duration::from_secs(2),inspect_capture(&db,&livetv,id,&path,byte_limit,policy_due))=>result.unwrap_or_else(|_|Err(mbl_core::Error::Unavailable("DVR storage/policy check timed out".into()))),
                    };
                    let inspected=match inspected {Ok(action)=>action,Err(error)=>{capture.kill().await;return Err(error);}};
                    match inspected {
                        CaptureCheck::Cancelled=> {capture.kill().await;cancelled=true;return Ok(None);},
                        CaptureCheck::StorageStop(reason)=> {capture.finish().await;source_failure=Some(reason);break;},
                        CaptureCheck::Continue=>{},
                    }
                    if policy_due {last_policy_check=std::time::Instant::now();}
                    if now_ms() >= row.end_time { capture.finish().await; break; }
                }
            }
            if unfit {
                capture.kill().await;
                let _ = tokio::fs::remove_file(&path).await;
                tracing::info!(recording_id = row.id, "recording as Matroska: MPEG-TS cannot hold this source");
                container = Container::Matroska;
                path = output.join(format!("{}.mkv", row.id));
                recordings::set_capture_path(&db, id, &path.to_string_lossy()).await?;
                capture = Capture::start(&ffmpeg, &channel.stream_url, &path, container, row.end_time - now_ms(), byte_limit)?;
            }
        }
        if source_failure.is_none() && tokio::fs::metadata(&path).await.is_ok_and(|m|m.len()>=byte_limit) {
            source_failure=Some("DVR recording size limit reached".into());
        }
        Ok(source_failure)
    }.await;
    if let Some(lease) = tuner_lease {
        lease.release().await;
    }
    if cancelled || abandoned(&db, id).await {
        let _ = tokio::fs::remove_file(&path).await;
        return;
    }
    let bytes = tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0);
    let result = match result {
        Ok(failure) if bytes > 0 => tokio::select! {
            _ = stop.cancelled() => Err(mbl_core::Error::Unavailable("Recording publication interrupted".into())),
            result = livetv.publish_recording_capture(id, failure.as_deref()) => result.map(|_| ()),
        },
        Ok(_) => Err(mbl_core::Error::Validation("Recording produced no media".into())),
        Err(error) => Err(error),
    };
    if result.is_ok() {
        return;
    } // Publication saves status and probed duration in one transaction.
    // A deletion racing with finalization must not leave either a file or catalogue item.
    if abandoned(&db, id).await {
        let _ = tokio::fs::remove_file(&path).await;
        return;
    }
    let error = result
        .err()
        .map(|e| e.to_string())
        .or_else(|| (bytes == 0).then(|| "Recording produced no media".into()));
    if let Err(error) = recordings::finish_recording(
        &db,
        id,
        false,
        &path.to_string_lossy(),
        bytes,
        0,
        error.as_deref(),
    )
    .await
    {
        tracing::error!(%error, "DVR final status write failed");
    }
}

/// How a capture is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    MpegTs,
    Matroska,
    /// For subtitle formats Matroska does not take either.
    MatroskaWithoutSubtitles,
}

struct Capture {
    child: tokio::process::Child,
    /// Completes when FFmpeg says that MPEG-TS cannot hold one of the streams.
    unfit: tokio::sync::oneshot::Receiver<()>,
}

impl Capture {
    fn start(
        ffmpeg: &Path,
        source: &str,
        path: &Path,
        container: Container,
        remaining_ms: i64,
        byte_limit: u64,
    ) -> mbl_core::Result<Self> {
        let mut command = Command::new(ffmpeg);
        // Matroska gets its length and index at the end, so FFmpeg is asked to stop on its input.
        let stdin = if container == Container::MpegTs {
            command.arg("-nostdin");
            Stdio::null()
        } else {
            Stdio::piped()
        };
        command
            .args(["-hide_banner", "-nostats", "-loglevel", "warning", "-n"])
            .args(["-protocol_whitelist", "http,https,tcp,tls,crypto"])
            .args(["-rw_timeout", "15000000", "-i", source])
            .args(["-t", &(remaining_ms.max(1) as f64 / 1000.0).to_string()])
            .args(["-fs", &byte_limit.to_string(), "-map", "0:v?", "-map", "0:a?"]);
        if container != Container::MatroskaWithoutSubtitles {
            command.args(["-map", "0:s?"]);
        }
        let format = if container == Container::MpegTs { "mpegts" } else { "matroska" };
        let mut child = command
            .args(["-c", "copy", "-f", format])
            .arg(path)
            .stdin(stdin)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(mbl_core::Error::internal)?;
        let (tell, unfit) = tokio::sync::oneshot::channel();
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(watch_warnings(stderr, tell));
        }
        Ok(Self { child, unfit })
    }

    /// End the capture with a readable file.
    async fn finish(&mut self) {
        if let Some(mut stdin) = self.child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            let _ = stdin.write_all(b"q").await;
            let _ = stdin.flush().await;
            let wait = tokio::time::timeout(std::time::Duration::from_secs(10), self.child.wait());
            if wait.await.is_ok() {
                return;
            }
        }
        self.kill().await;
    }

    async fn kill(&mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

/// Reads all FFmpeg says, so that it never waits for a full pipe, and passes on one warning.
async fn watch_warnings(
    mut stderr: tokio::process::ChildStderr,
    tell: tokio::sync::oneshot::Sender<()>,
) {
    use tokio::io::AsyncReadExt;
    const WARNING: &[u8] = b"is muxed as a private data stream";
    let mut tell = Some(tell);
    let mut buffer = vec![0; 4096];
    let mut kept = 0;
    while let Ok(read) = stderr.read(&mut buffer[kept..]).await {
        if read == 0 {
            break;
        }
        let filled = kept + read;
        if tell.is_some() && buffer[..filled].windows(WARNING.len()).any(|w| w == WARNING) {
            tell.take().map(|tell| tell.send(()));
        }
        // The text can be split between two reads.
        kept = filled.min(WARNING.len());
        buffer.copy_within(filled - kept..filled, 0);
    }
    // Keep the channel open until FFmpeg has ended; a closed one means the same as no warning.
}

enum CaptureCheck {
    Continue,
    Cancelled,
    StorageStop(String),
}
async fn inspect_capture(
    db: &Db,
    livetv: &mbl_service::LiveTvService,
    id: RecordingId,
    path: &std::path::Path,
    limit: u64,
    policy_due: bool,
) -> mbl_core::Result<CaptureCheck> {
    let Some(row) = recordings::get_recording(db, id).await?.filter(|r| r.status == "recording")
    else {
        return Ok(CaptureCheck::Cancelled);
    };
    if policy_due {
        livetv.authorize_recording_job(&row).await?;
    }
    if let Err(error) = livetv.recording_storage_limit().await {
        return Ok(CaptureCheck::StorageStop(error.to_string()));
    }
    if tokio::fs::metadata(path).await.is_ok_and(|m| m.len() >= limit) {
        return Ok(CaptureCheck::StorageStop("DVR recording size limit reached".into()));
    }
    Ok(CaptureCheck::Continue)
}

async fn abandoned(db: &Db, id: RecordingId) -> bool {
    match recordings::get_recording(db, id).await {
        Ok(None) => true,
        Ok(Some(row)) => matches!(row.status.as_str(), "failed" | "cancelled"),
        Err(_) => false,
    }
}

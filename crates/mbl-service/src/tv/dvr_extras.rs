//! What a finished recording is looked through for once, in the background: captions sent as
//! teletext or inside the picture (CEA-608/708), saved as subtitle files, and ad breaks.
use super::Dvr;
use async_trait::async_trait;
use mbl_core::{Error, ItemId, RecordingId, Result, time::now_ms};
use mbl_db::repo::{markers::MarkersRepo, media, recordings};
use mbl_jobs::{JobCtx, JobHandler, kinds};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

/// Subtitle files one recording can get: a few teletext languages and the closed captions.
const MAX_CAPTIONS: usize = 4;
/// Shorter recordings are not looked through for ad breaks.
const MIN_AD_SEARCH_MS: i64 = 5 * 60_000;
const CAPTION_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Default, serde::Deserialize)]
struct Probed {
    #[serde(default)]
    streams: Vec<ProbedStream>,
    #[serde(default)]
    frames: Vec<ProbedFrame>,
}
#[derive(serde::Deserialize)]
struct ProbedStream {
    index: u32,
    #[serde(default)]
    codec_name: String,
    /// A hex dump of the teletext descriptor: two bytes per page.
    #[serde(default)]
    extradata: String,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}
#[derive(serde::Deserialize)]
struct ProbedFrame {
    #[serde(default)]
    side_data_list: Vec<std::collections::HashMap<String, serde_json::Value>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Caption {
    /// A page the channel names as subtitles, with its language.
    Teletext { stream: u32, page: String, language: Option<String> },
    /// Inside the first video stream.
    Closed,
}

/// The subtitle pages of a teletext stream. Its descriptor lists pages with a type and a
/// language; type 2 is subtitles, 5 subtitles for the hard of hearing (ETSI EN 300 468).
fn teletext_pages(stream: &ProbedStream) -> Vec<Caption> {
    let bytes: Vec<u8> = stream
        .extradata
        .lines()
        .filter_map(|line| line.split_once(": "))
        // The hexadecimal columns end where two spaces begin the text column.
        .filter_map(|(_, rest)| rest.split("  ").next())
        .flat_map(str::split_whitespace)
        .flat_map(|word| {
            (0..word.len() / 2)
                .filter_map(|i| u8::from_str_radix(word.get(i * 2..i * 2 + 2)?, 16).ok())
        })
        .collect();
    let languages: Vec<&str> =
        stream.tags.get("language").map(|l| l.split(',').collect()).unwrap_or_default();
    let found: Vec<Caption> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, page)| matches!(page[0] >> 3, 2 | 5))
        .map(|(n, page)| Caption::Teletext {
            stream: stream.index,
            // Magazine 8 is sent as 0; the page number is two decimal digits in hex.
            page: format!("{}{:02x}", if page[0] & 7 == 0 { 8 } else { page[0] & 7 }, page[1]),
            language: languages.get(n).map(|l| (*l).to_owned()),
        })
        .collect();
    if !found.is_empty() {
        return found;
    }
    // Nothing named: take what the pages themselves say.
    vec![Caption::Teletext {
        stream: stream.index,
        page: "subtitle".into(),
        language: languages.first().map(|l| (*l).to_owned()),
    }]
}

/// SRT text without FFmpeg's font and position marks, which not every player removes.
fn plain_srt(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['<', '{']) {
        let (before, mark) = rest.split_at(at);
        out.push_str(before);
        let end = if mark.starts_with("<font") || mark.starts_with("</font") {
            mark.find('>')
        } else if mark.starts_with("{\\") {
            mark.find('}')
        } else {
            None
        };
        match end {
            Some(end) => rest = &mark[end + 1..],
            None => {
                out.push_str(&mark[..1]);
                rest = &mark[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl Dvr {
    pub(super) fn caption_names(id: RecordingId) -> impl Iterator<Item = String> {
        (0..MAX_CAPTIONS).flat_map(move |n| {
            [format!("{}.captions{n}.srt", id.0), format!("{}.captions{n}.tmp", id.0)]
        })
    }

    /// Look through one recording. A part that fails is logged and left out: the recording
    /// itself is already playable.
    async fn process(&self, id: RecordingId, item: ItemId, stored: Option<&str>) -> Result<()> {
        let path = self.checked_path(id, stored).await?;
        let tools = self
            .tools
            .as_ref()
            .ok_or_else(|| Error::Unavailable("ffmpeg is unavailable".into()))?;
        let part = media::parts_for_item(&self.db, item)
            .await?
            .into_iter()
            .next()
            .ok_or(Error::NotFound)?;
        match self.find_captions(tools, &path).await {
            Ok(found) => {
                for (n, caption) in found.iter().take(MAX_CAPTIONS).enumerate() {
                    if let Err(error) =
                        self.save_captions(tools, id, part.id, &path, n, caption).await
                    {
                        tracing::warn!(recording_id = id.0, %error, "captions could not be read");
                    }
                }
            }
            Err(error) => {
                tracing::warn!(recording_id = id.0, %error, "captions could not be looked for");
            }
        }
        let duration = part.duration_ms.unwrap_or(0);
        if self.settings().await.find_ads && duration >= MIN_AD_SEARCH_MS {
            let length = u64::try_from(duration).unwrap_or(0);
            match mbl_analysis::ads::detect_ads(&tools.ffmpeg, &path, length).await {
                Ok(breaks) => {
                    let rows: Vec<(i64, i64, f64)> = breaks
                        .iter()
                        .filter_map(|b| {
                            Some((
                                i64::try_from(b.start_ms).ok()?,
                                i64::try_from(b.end_ms).ok()?,
                                b.confidence,
                            ))
                        })
                        .collect();
                    MarkersRepo::new(self.db.clone())
                        .replace_ads(item, part.id, &rows, now_ms())
                        .await?;
                    tracing::info!(
                        recording_id = id.0,
                        breaks = rows.len(),
                        "recording searched for ads"
                    );
                }
                // Radio and pictures without sound end up here too.
                Err(error) => {
                    tracing::info!(recording_id = id.0, %error, "no ad search in this recording");
                }
            }
        }
        Ok(())
    }

    async fn find_captions(&self, tools: &mbl_probe::FfTools, path: &Path) -> Result<Vec<Caption>> {
        let streams = run_ffprobe(
            tools,
            path,
            &[
                "-show_data",
                "-show_entries",
                "stream=index,codec_name,extradata:stream_tags=language",
            ],
        )
        .await?
        .streams;
        let mut found: Vec<Caption> = streams
            .iter()
            .filter(|stream| stream.codec_name == "dvb_teletext")
            .flat_map(teletext_pages)
            .collect();
        // Closed captions are only seen on the pictures: look at a few seconds here and there,
        // since the first minutes can be a programme or an advert without them.
        let frames = run_ffprobe(
            tools,
            path,
            &[
                "-select_streams",
                "v:0",
                "-read_intervals",
                "%+2,300%+2,1200%+2",
                "-show_entries",
                "frame_side_data=side_data_type",
            ],
        )
        .await
        .unwrap_or_default()
        .frames;
        if frames.iter().flat_map(|frame| &frame.side_data_list).any(|data| {
            data.get("side_data_type")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|kind| kind.contains("Closed Captions"))
        }) {
            found.push(Caption::Closed);
        }
        Ok(found)
    }

    async fn save_captions(
        &self,
        tools: &mbl_probe::FfTools,
        id: RecordingId,
        part: mbl_core::PartId,
        path: &Path,
        n: usize,
        caption: &Caption,
    ) -> Result<()> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Validation("Non-UTF-8 DVR path".into()))?;
        let target = self.root.join(format!("{}.captions{n}.srt", id.0));
        let target_str =
            target.to_str().ok_or_else(|| Error::Validation("Non-UTF-8 DVR path".into()))?;
        if media::external_subtitle_index(&self.db, part, target_str).await?.is_some() {
            return Ok(());
        }
        let temporary = format!("{}.captions{n}.tmp", id.0);
        let mut command = Command::new(&tools.ffmpeg);
        // Working in the folder keeps its path out of the filter text, where it would need
        // escaping; the file's own name is only the recording's number.
        command.current_dir(&self.root).args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        let (map, language, title) = match caption {
            Caption::Teletext { stream, page, language } => {
                // A page stays until the next one is sent, so FFmpeg has to look ahead for when
                // each text ends.
                command.args(["-fix_sub_duration", "-txt_page", page, "-txt_format", "text"]);
                command.args(["-i", name]);
                let language = language.as_deref().filter(|l| l.len() == 3).unwrap_or("und");
                (format!("0:{stream}"), language, "Teletext")
            }
            Caption::Closed => {
                command.args(["-f", "lavfi", "-i", &format!("movie={name}[out0+subcc]")]);
                ("0:s:0".to_owned(), "und", "Closed captions")
            }
        };
        let run = command
            .args(["-y", "-map", &map, "-c:s", "subrip", "-f", "srt", &temporary])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status();
        let status = tokio::time::timeout(CAPTION_TIMEOUT, run)
            .await
            .map_err(|_| Error::Unavailable("reading captions timed out".into()))??;
        let temporary = self.root.join(temporary);
        let empty = !tokio::fs::metadata(&temporary).await.is_ok_and(|m| m.len() > 0);
        if !status.success() || empty {
            let _ = tokio::fs::remove_file(&temporary).await;
            if empty && status.success() {
                return Ok(()); // The stream was announced, but nothing was said in it.
            }
            return Err(Error::Unavailable(format!("FFmpeg exited with {status}")));
        }
        let text = tokio::fs::read(&temporary).await?;
        tokio::fs::write(&temporary, plain_srt(&String::from_utf8_lossy(&text))).await?;
        tokio::fs::rename(&temporary, &target).await?;
        media::add_external_subtitle(&self.db, part, language, Some(title), target_str).await?;
        Ok(())
    }
}

async fn run_ffprobe(tools: &mbl_probe::FfTools, path: &Path, what: &[&str]) -> Result<Probed> {
    let mut input = std::ffi::OsString::from("file:");
    input.push(path);
    let run = Command::new(&tools.ffprobe)
        .args(["-v", "error", "-of", "json"])
        .args(what)
        .arg(input)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), run)
        .await
        .map_err(|_| Error::Unavailable("ffprobe timed out".into()))??;
    serde_json::from_slice(&output.stdout).map_err(Error::internal)
}

impl crate::LiveTvService {
    /// Queue the search for captions and ads when a recording has not been looked through.
    pub(crate) async fn queue_recording_extras(&self) -> Result<()> {
        let (Some(jobs), Some(dvr)) = (&self.jobs, &self.dvr) else { return Ok(()) };
        if !recordings::unprocessed(&dvr.db, 1).await?.is_empty() {
            jobs.enqueue(kinds::DVR_EXTRAS, &serde_json::json!({}), mbl_jobs::Priority::Idle)
                .await?;
        }
        Ok(())
    }

    /// Look through the recordings that have not been, newest first. Dropping the future stops
    /// FFmpeg and leaves the recording at hand for the next run.
    pub async fn process_recordings(&self) -> Result<()> {
        let Some(dvr) = &self.dvr else { return Ok(()) };
        while let Some((id, item, path)) = recordings::unprocessed(&dvr.db, 1).await?.pop() {
            let id = RecordingId(id);
            if let Err(error) = dvr.process(id, ItemId(item), path.as_deref()).await {
                tracing::warn!(recording_id = id.0, %error, "recording was not looked through");
            }
            recordings::mark_processed(&dvr.db, id, now_ms()).await?;
        }
        Ok(())
    }
}

/// Looks through finished recordings; steps aside for playback and heat.
pub struct RecordingExtrasJobHandler {
    pub livetv: crate::LiveTvService,
    pub playback: crate::PlaybackService,
}

#[async_trait]
impl JobHandler for RecordingExtrasJobHandler {
    fn kind(&self) -> &'static str {
        kinds::DVR_EXTRAS
    }

    async fn run(&self, ctx: JobCtx, _payload: serde_json::Value) -> Result<()> {
        tokio::select! {
            () = ctx.cancel.cancelled() => Ok(()),
            () = async {
                while !(mbl_jobs::ActivityProbe::playback_active(&self.playback)
                    || mbl_jobs::ActivityProbe::thermal_throttled(&self.playback))
                {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            } => Err(mbl_jobs::yield_to_idle()),
            result = self.livetv.process_recordings() => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_pages_come_from_the_teletext_descriptor() {
        let mut stream = ProbedStream {
            index: 4,
            codec_name: "dvb_teletext".into(),
            // Page 100 (the first page), 199 and 888 (subtitles), 150 (for the hard of hearing).
            extradata: "\n00000000: 0900 1199 1088 2950                      .......P\n".into(),
            tags: [("language".to_owned(), "swe,swe,fin,dan".to_owned())].into(),
        };
        let page = |page: &str, language: &str| Caption::Teletext {
            stream: 4,
            page: page.into(),
            language: Some(language.into()),
        };
        assert_eq!(
            teletext_pages(&stream),
            [page("199", "swe"), page("888", "fin"), page("150", "dan")]
        );
        stream.extradata = "\n".into();
        assert_eq!(teletext_pages(&stream), [page("subtitle", "swe")]);
    }

    #[test]
    fn marks_are_removed_and_other_text_is_kept() {
        assert_eq!(
            plain_srt("<font face=\"Monospace\">{\\an7}1 < 2 {sic} å</font>\n<i>x</i> <"),
            "1 < 2 {sic} å\n<i>x</i> <"
        );
    }
}

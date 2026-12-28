//! What time it was at each place in a recording.
//!
//! Frigate may leave out what it saw no motion in, so an hour can be a video of 26 minutes. The
//! list its own player builds the video from says which files are in it, how long each is and, in
//! the file's name, when it began.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// Files start on a whole second in Frigate's names, so they seldom fit exactly together.
const SAME_PART_MS: i64 = 1_500;

/// A stretch of a recording without gaps in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordedPart {
    /// Where in the video it begins (ms).
    pub position: i64,
    /// What time it was then (ms since 1970, UTC).
    pub start: i64,
    /// How long it is (ms).
    pub duration: i64,
}

/// The parts of the video that Frigate describes; empty when it does not say when they were.
pub(super) fn parts_of(described: &Value) -> Vec<RecordedPart> {
    let files = described["sequences"][0]["clips"].as_array();
    let lengths = described["durations"].as_array();
    let (Some(files), Some(lengths)) = (files, lengths) else { return Vec::new() };
    if files.len() != lengths.len() {
        return Vec::new();
    }
    let mut parts: Vec<RecordedPart> = Vec::new();
    let mut position = 0;
    for (file, length) in files.iter().zip(lengths) {
        let began = file["path"].as_str().and_then(began);
        let length = length.as_i64().filter(|ms| (1..=super::DAY_MS).contains(ms));
        // Without one of them, everything after it would show the wrong time.
        let (Some(began), Some(duration)) = (began, length) else { return Vec::new() };
        let start = began + file["clipFrom"].as_i64().unwrap_or(0).clamp(0, super::DAY_MS);
        match parts.last_mut() {
            Some(last) if (last.start + last.duration - start).abs() <= SAME_PART_MS => {
                last.duration += duration;
            }
            _ => parts.push(RecordedPart { position, start, duration }),
        }
        position += duration;
    }
    parts
}

/// When a file began, from its name: `…/2026-12-26/07/Yard/05.10.mp4`, in UTC.
fn began(path: &str) -> Option<i64> {
    let mut names = path.rsplit('/');
    let (minute, second) = names.next()?.strip_suffix(".mp4")?.split_once('.')?;
    let (_camera, hour, day) = (names.next()?, names.next()?, names.next()?);
    let format = &time::format_description::well_known::Rfc3339;
    let at = time::OffsetDateTime::parse(&format!("{day}T{hour}:{minute}:{second}Z"), format);
    Some(at.ok()?.unix_timestamp() * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 2025-12-25 23:00:00 UTC.
    const ELEVEN: i64 = 1_766_703_600_000;

    fn described(files: &[(&str, i64)]) -> Value {
        let clips: Vec<Value> = files
            .iter()
            .map(|(name, _)| json!({ "type": "source", "path": format!("/media/frigate/recordings/{name}.mp4") }))
            .collect();
        let durations: Vec<i64> = files.iter().map(|(_, ms)| *ms).collect();
        json!({ "durations": durations, "sequences": [{ "clips": clips }] })
    }

    fn part(position: i64, start: i64, duration: i64) -> RecordedPart {
        RecordedPart { position, start, duration }
    }

    #[test]
    fn files_that_follow_each_other_are_one_part() {
        let hour = described(&[
            ("2025-12-25/23/Yard/00.00", 10_040),
            ("2025-12-25/23/Yard/00.10", 9_960),
            ("2025-12-25/23/Yard/00.20", 10_000),
        ]);
        assert_eq!(parts_of(&hour), [part(0, ELEVEN, 30_000)]);
    }

    #[test]
    fn a_gap_begins_a_new_part_also_over_midnight() {
        let night = described(&[
            ("2025-12-25/23/Yard/00.00", 10_000),
            ("2025-12-25/23/Yard/20.00", 10_000),
            ("2025-12-26/00/Yard/00.05", 10_000),
        ]);
        assert_eq!(
            parts_of(&night),
            [
                part(0, ELEVEN, 10_000),
                part(10_000, ELEVEN + 20 * 60_000, 10_000),
                part(20_000, ELEVEN + 3_605_000, 10_000),
            ]
        );
    }

    #[test]
    fn small_differences_do_not_add_up() {
        // Each file is 100 ms longer than the names say: after a while the clock is set again.
        let names: Vec<String> =
            (0..60).map(|n| format!("2025-12-25/23/Yard/{:02}.{:02}", n / 6, n % 6 * 10)).collect();
        let files: Vec<(&str, i64)> = names.iter().map(|name| (name.as_str(), 10_100)).collect();
        let parts = parts_of(&described(&files));
        for n in 0..60_i64 {
            let position = n * 10_100;
            let last = parts.iter().rfind(|part| part.position <= position);
            let shown = last.map(|part| part.start + position - part.position);
            let off = shown.map(|shown| (shown - ELEVEN - n * 10_000).abs());
            assert!(off.is_some_and(|off| off <= SAME_PART_MS), "{n}: {off:?}");
        }
    }

    #[test]
    fn a_video_that_begins_inside_a_file_says_so() {
        let mut described = described(&[("2025-12-25/23/Yard/00.00", 6_000)]);
        described["sequences"][0]["clips"][0]["clipFrom"] = json!(4_000);
        assert_eq!(parts_of(&described), [part(0, ELEVEN + 4_000, 6_000)]);
    }

    #[test]
    fn no_times_are_better_than_wrong_ones() {
        let one = "2025-12-25/23/Yard/00.00";
        let mut uneven = described(&[(one, 10_000), (one, 10_000)]);
        uneven["durations"] = json!([10_000]);
        for unknown in [
            json!(null),
            json!({ "success": false }),
            uneven,
            described(&[(one, 0)]),
            // A finished clip, as Frigate up to 0.15 may keep an event.
            described(&[("clips/Yard-1766700000.5-abc", 10_000)]),
            described(&[(one, 10_000), ("2025-13-45/23/Yard/00.10", 10_000)]),
        ] {
            assert!(parts_of(&unknown).is_empty(), "{unknown}");
        }
    }
}

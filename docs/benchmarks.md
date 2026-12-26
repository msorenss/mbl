# Performance: measured and aimed for

> **2026-12-26:** The table that stood here since v1.0.0 (cold start, memory, scan speed, time to first
> frame and more) has been withdrawn. There is no record of how those figures were measured and no benchmark in
> the repository that repeats them, and some described things MBL does not have, such as hardware H.264
> encoding on a Raspberry Pi 5. Please do not quote them.

What follows is only what has a date, a machine and a note in the [work log](../AGENTS.md) or the handbook.

## Measured

### Raspberry Pi 5, with Frigate running beside MBL

| What | Result | Noted |
|---|---|---|
| 1080p film converted to 1280 px wide (x264 `superfast`, CRF 23) | 1.08× real time (0.91× with `veryfast`, CRF 21) | [Handbook](book/src/hardware-acceleration.md) |
| Jump in a converted film: first 6-second piece ready | 3.0–3.1 s | 2026-12-15 |
| The same with 2-second pieces, used since v2.7.0 | 1.7–1.8 s | 2026-12-15 |
| A 60-second clip prepared as a 720p download | 7.8 MB in 32 s | 2026-12-09 |
| Turning on YouTube, from the press to running | 8.5 s | [Plan](plans/youtube-one-click.md), 2026-12-23 |
| Voice separation "Fast" through MBL | 7.6 s per minute of music, about 700 MB of memory | 2026-12-25 |
| Voice separation "Best quality" | about 142 s per minute of music | 2026-12-25 |

### Hailo-10H on the same Raspberry Pi 5

| What | Result |
|---|---|
| Finding people and objects in a frame (YOLOv11s) | about 0.1 s |
| One sentence about the scene (Qwen2-VL 2B, HailoRT 5.4.0) | 6–11 s; about 45 s the first time, while the model loads |
| The same with Qwen3-VL 2B | about 14 s; about 50 s the first time |
| 40 s of English speech to text (Whisper Base) | 7 s |
| The assistant writing (Qwen2.5 1.5B) | 6–7 words a second in English, first word after 2–3 s |

### Windows PC (Intel i7-4790K)

| What | Result | Noted |
|---|---|---|
| Voice separation "Fast", 36 s of music | 1.6 s | 2026-12-25 |
| Voice separation "Best quality", 36 s of music | 25 s | 2026-12-25 |

## Aimed for

The [original plan](../PLAN.md#21-success-metrics-for-v10) has targets for memory, scan speed and start time on a Raspberry Pi 4 and 5.
They are **targets**; nobody has measured MBL against them yet.

## Adding a measurement

Write down the machine, MBL's version, what else was running, the file (codec, resolution, bitrate) and how the time was
taken, so that someone else can repeat it. A Raspberry Pi that has just scanned a library is still busy with
seek previews and subtitles; wait until the jobs are done, or the figures come out too slow.

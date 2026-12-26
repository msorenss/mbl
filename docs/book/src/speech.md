# Speech and voices

The player chat and the assistant chat can listen to you and read answers
aloud. Both are off until you use them.

## Talking

**Talk** records while you hold it, or from one click to the next. Once you
have said something, it stops on its own after 1.5 seconds of silence (after 8
seconds if nothing was said, at most 60 seconds). The microphone is only on
while the button shows **Listening…**.

- With a Whisper model on a Hailo-10H (`Whisper-Base.hef` or `Whisper-Small.hef`
  in `/var/lib/mbl/models`), speech is recognised on the server and never
  leaves the house. Install the model under **Administration → AI → Engines & models**, see
  [Setting up a Hailo NPU](hailo-setup.md).
- Without the NPU (Windows, PCs), whisper.cpp does the same on the server once it
  and a `ggml` model are installed, see
  [AI without a Hailo NPU](ai-without-npu.md).
- Otherwise the browser's own recognition is used (Chrome sends the audio to
  Google). The button's tooltip says which one is used.

`GET /api/v1/speech/status` reports what is available; `POST
/api/v1/speech/transcribe?language=` takes a recording of at most 60 seconds
(4 MB).

## Reading aloud

**Read replies aloud** (per chat, off by default) speaks answers with the
browser's voice for the language. In the player the film is turned down while
it speaks.

Some browsers have no voices at all, for example Chromium on Raspberry Pi OS.
MBL then warns when you turn reading aloud on and uses the server's voice
instead, if one is installed.

## Server voices (Piper)

**Administration → AI → Voices** installs
[Piper](https://github.com/rhasspy/piper) and voices for the languages you
choose. Piper (release 2023.11.14-2) is downloaded from its GitHub release and
the voices from Hugging Face (`rhasspy/piper-voices` v1.0.0); both are stored
under the database folder (`piper/` and `voices/`). Speech is made on the
server, one sentence at a time, at most 2,000 characters, and played in the
browser.

The catalogue only lists voices whose licence allows it (CC0, public domain or
CC BY 4.0 with credit); the licence is shown next to each voice. Piper is MIT
licensed; its download includes espeak-ng (GPL-3.0), run as a separate program.

API: `POST /api/v1/speech/say` (returns WAV), `GET /api/v1/speech/voices`,
`POST /api/v1/speech/piper`, `POST/DELETE /api/v1/speech/voices/{language}`.

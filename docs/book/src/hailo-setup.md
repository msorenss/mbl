# Setting up a Hailo NPU

A Hailo NPU lets MBL look at the picture and listen to speech without sending anything out of
the house. This page takes you from a bare board to working scene descriptions and speech
recognition. Most of it is a one-off; the models themselves are installed from MBL.

## What you get

| Board | Raspberry Pi product | What MBL does with it |
|---|---|---|
| **Hailo-10H** | AI HAT+ 2 | Objects and people in the picture (YOLO), a sentence describing the scene (Qwen-VL), speech to text for **Talk** (Whisper) |
| **Hailo-8 / 8L** | AI HAT+, AI Kit | Objects and people in the picture (YOLO). No scene sentences or speech: those models need the Hailo-10H's own memory |
| None | | The companion still works from dialogue and metadata; the "picture" is only a rough colour guess, marked as such |

Without a Hailo board, for example on a Windows PC, a graphics card or the processor can do the same jobs, see
[AI without a Hailo NPU](ai-without-npu.md).

## 1. Fit the board and follow MBL

Fit the board on the Raspberry Pi 5, start it and open **Administration → AI → Engines & models →
AI models for the NPU**. (The section shows when MBL finds a Hailo board.) MBL looks at what the
server has and shows **the next thing to do**, with the command to copy:

- **The driver and HailoRT are missing:** the command installs them together with the small tool
  (`g++`) MBL needs, and restarts the Pi. For a Hailo-10H that is

  ```bash
  sudo apt update && sudo apt install hailo-h10-all g++ && sudo reboot
  ```

  and for a Hailo-8 / 8L the same with `hailo-all`.
- **Raspberry Pi OS is too old:** Raspberry Pi has packages for the Hailo-10H only for Trixie, not
  for Bookworm.
- **Only `g++` is missing:** `sudo apt install g++ && sudo systemctl restart mbl`.

On other systems than Raspberry Pi OS MBL says what is missing; install the driver and HailoRT from
Hailo's Developer Zone there.

## 2. Install the models

When nothing is missing, press **Install recommended**. MBL then downloads what this server lacks:

- **Qwen2-VL 2B** (2.3–3.3 GB, depending on the version): describes the scene in a sentence for the companion and the assistant.
- **Whisper Base** (130 MB): speech to text for **Talk** in the chats.

A job that already has a model is left alone. Every model also has its own **Download**, which fetches the build that matches your HailoRT version from Hailo's server
(`dev-public.hailo.ai/v<version>/…`), checks that HailoRT can read it and puts it in
`/var/lib/mbl/models`. No restart is needed. **In use** shows which file MBL picks for each job.
Pick one model per job; the alternatives (Qwen3-VL, Whisper Small and Medium) are there if you want
to try them.

### Which HailoRT version?

**Models for each HailoRT version** on the same page shows what each version gives and which ones
work on your server:

| HailoRT | New models |
|---|---|
| 5.1.1 | Qwen2-VL 2B, Whisper Base; for the assistant Qwen2.5 1.5B |
| 5.2.0 | Whisper Small |
| 5.3.0 | Qwen3-VL 2B; for the assistant Qwen3 1.7B |
| 5.5.0 | Qwen3-VL 4B, Whisper Medium; for the assistant Qwen3 4B |

A newer version also runs the models of the older ones. Raspberry Pi packages 5.1.1 at the time of
writing, which is enough to begin with. For a newer one, download the `h10-hailort-pcie-driver` and
`h10-hailort` packages of the same version from Hailo's Developer Zone (free account), install both
with `sudo apt install ./*.deb`, and see *Upgrading HailoRT* below. The driver, the HailoRT library
and everything that uses the board (MBL's models, Frigate) must be **the same version**; mixing
versions is the most common cause of trouble.

MBL's models have been tried with HailoRT 5.4 and 5.5. The calls MBL makes are the same in 5.1.1, but
it has not been run on a board with that version yet.

**Qwen3-VL 4B** (6.5 GB) gives the most accurate scene sentences but is published only for
HailoRT 5.5.0 and newer; with an older HailoRT the page says **Needs HailoRT 5.5.0** instead of
offering a download. Hailo's figures for 5.5.0: about 2.3 words per second against 4.9 for Qwen3-VL
2B and 7.1 for Qwen2-VL 2B, and about 22 seconds to load. It takes nearly all of the board's 8 GB,
so it does not fit next to Whisper or a language model. On a Pi 5 running Frigate's detector
(and MBL's own YOLO) it did not load: HailoRT answered `HAILO_RESOURCE_EXHAUSTED`, and the failed
load also dropped the other connections, so Frigate restarted once. MBL then writes "does not fit
in the board's memory" in the NPU log and waits at least 30 minutes before trying again. When it
is installed MBL uses it before the 2B models; remove it to go back.

Which to choose: Qwen's own tests (full precision) put the 4B model clearly ahead of the 2B
(MMStar 69.8 against 58.3, RealWorldQA 70.9 against 63.9, fewer invented details), and the 2B
slightly ahead at counting things. Hailo's builds use 4-bit weights, so the gap on the board may
differ. With Frigate on the same board, Qwen3-VL 2B is the practical choice.

Object detection uses YOLO. If Frigate is installed, MBL uses Frigate's compiled YOLO models from
its `model_cache`; otherwise pick a `.hef` with **Choose .hef** on the same page.

## 3. Check that it works

- **Administration → Hardware & transcoding** shows the NPU's temperature and load, and the self-test includes an NPU run.
- In the player chat, turn on **Screenshots to the AI** (or just ask the built-in companion what
  is going on): the context then includes what is on screen. The first scene sentence takes
  about 45 seconds while the model loads; after that 6–11 seconds per frame on a Raspberry Pi 5.
- **Talk** in a chat should say "Speech is recognized on this server" in its tooltip.
- **Administration → AI → Engines & models → AI models for the NPU → NPU log** shows what the models do, newest first: the
  objects YOLO found, the vision model's scene sentences, what Whisper heard, model loads and
  failures, each with the model file, the place in the film and how long it took. It updates every
  few seconds while open and keeps the latest 300 events since MBL started (also
  `GET /api/v1/system/logs?kind=npu`, admins only). Measured on a Pi 5 with Frigate running:
  Qwen3-VL 2B about 14 seconds per scene sentence, about 50 seconds for the first one while it
  loads. The counters above it ("Since start: … frames analysed, … scene descriptions") update every
  3 seconds while the page is visible. Openings such as "Based on the provided image," are taken
  off scene sentences before they are used and logged.

## Sharing the board with Frigate

With HailoRT 5 the Hailo-10H runs its own server on the board, and every program on the Pi
(Frigate, MBL, `hailortcli`) connects to it as a client. There is no separate sharing service any
more: an old `hailort.service` that starts `hailort_service` belongs to HailoRT 4 and only fails
(see troubleshooting). Each connection uses a pair of the board's DMA channels, and there are
only so many, so programs that hold connections they do not use can lock others out.

MBL is careful about this:

- It connects only when a model is actually needed, with one shared connection per model for
  the whole server.
- It lets go of the detection model after 2 minutes without use, and of the scene description
  model after 15 minutes. Loading the description model takes about 45 seconds, and while it
  loads Frigate's detections run slower (in a test, about 40 ms became up to 180 ms for that
  time, then back to normal). So MBL loads it once per viewing: as soon as a companion joins the
  session, not in the middle of a conversation, and keeps it while the companion uses it.
- Running at the same time is fine: in the same test Frigate detected at its usual speed while
  MBL described scenes and transcribed speech.
- When a connection or a description fails (for example `HAILO_DRIVER_OPERATION_FAILED` or
  "vdma channels" because Frigate holds the board), MBL steps back instead of trying again for
  every frame: detection waits 2 minutes, scene descriptions 5, 10, 20 and then 30 minutes, and
  the description model is released. Turning **Let MBL use the NPU** off and on starts over.
- **Let MBL use the NPU** on the same page turns it off completely; MBL then releases
  everything at once and the companion works from dialogue and metadata only. Turn it off if
  Frigate needs the board to itself.
- The page also shows what MBL has loaded right now, how many frames, descriptions and
  transcriptions it has done since it started and the last problem, so you can see whether the
  NPU is doing anything useful.

Keep Frigate's image on the same HailoRT version as the system. The Hailo-10H has 8 GB of its own
memory; Frigate's YOLO, the scene model and Whisper fit together, a large language model as well
usually does not.

## The assistant on the NPU

**This is an experiment.** It is off until you choose it, and a larger model elsewhere is the better
assistant.

On a Hailo-10H the built-in assistant can run on the board, without a cloud service, an account or
another program:

1. **Administration → AI → Engines & models → AI models for the NPU:** **Download** a language model.
   Qwen2.5 1.5B (about 2.5 GB) works with every HailoRT version.
2. Press **Use for the assistant** beside it. The assistant is now on and uses that model.

To change it later, open **Administration → AI → Assistant** and choose the provider **This server's
NPU**. **Test connection** there says whether the model answers and can use tools.

What to expect: these models are small and remember only the last part of a conversation. They
suit short questions such as "do I have anything with Al Pacino?". They can search the library, open
a title, see what you have watched and start a film; they cannot see pictures, change settings or do
the other things a larger model can. The first answer after a pause waits for the model to load, and
MBL lets go of the model after 10 minutes without questions.

The board holds one language or vision model at a time. While you talk with the assistant, and for two
minutes after, MBL does not describe scenes on the board; the models then change places by themselves,
which takes up to about a minute.

**Use English with these models.** In our trial Qwen2.5 1.5B found the right titles for four of five
questions in English and none in Swedish, and Qwen3 1.7B did worse and was slower. For other languages,
or for better answers, connect the assistant to Ollama on a computer with a graphics card, or to a cloud
service. If Frigate uses the same board, its detection is slower while the assistant writes. In one
trial Frigate restarted when one language model replaced another; MBL now pauses between them.

If the board has no room for the language model, MBL unloads its scene description model and tries
once more. If it still does not fit, the chat says so: use the smallest model, or see *Memory on the
board* below.

### Memory on the board

The Hailo-10H has 8 GB of its own memory. Frigate's YOLO, MBL's scene model (Qwen2-VL, about
3.3 GB) and Whisper fit together; a language model on top usually does not. Choose what matters most
to you:

- Assistant on the NPU: let the companion work without scene sentences (or remove Qwen2-VL on the
  AI page).
- Scene sentences: keep Qwen2-VL and run the assistant elsewhere.

### If you used Hailo-Ollama

Earlier versions of MBL could start Hailo's own model server, Hailo-Ollama, for the assistant. MBL no
longer does: it runs the same kind of models itself, without that program.

- If the assistant used the Hailo-Ollama that MBL started, it now uses the provider **This server's
  NPU** with the same model, or Qwen2.5 1.5B if MBL does not have yours. **Download** the model once
  under **Engines & models**; until then the assistant says that it is not downloaded.
- The models Hailo-Ollama downloaded are left in `/var/lib/mbl/hailo-ollama` and can take several GB.
  MBL does not use them. See how much with the first command, and delete them with the second when you
  are sure:

```bash
sudo du -sh /var/lib/mbl/hailo-ollama
```

```bash
sudo rm -r /var/lib/mbl/hailo-ollama
```

- If you run Hailo-Ollama yourself, as a service of your own, nothing changes: the assistant keeps
  using it, shown as **Other OpenAI-compatible server** with the address `http://127.0.0.1:8000/v1`.

## Upgrading HailoRT

Upgrade everything together, in this order:

1. Stop Frigate and MBL: `sudo systemctl stop mbl`.
2. Install the new driver and HailoRT packages of the same version (`sudo apt-mark unhold` first if you held them), then reboot.
3. Update Frigate's image to the same HailoRT version.
4. In MBL, **Remove** the old models and **Download** them again: models are built for one
   HailoRT version.
5. Start MBL again.

## Troubleshooting

| What you see | What to do |
|---|---|
| "No Hailo NPU was found" | Check that `lspci` lists a Hailo board and that PCIe is on; a Hailo-10H then appears as `/dev/h1x-0`, a Hailo-8 as `/dev/hailo0`. Reboot after installing the driver |
| "HailoRT is not installed" | Run the command the page shows; `hailortcli --version` must work |
| "These models need a Hailo-10H" | A Hailo-8 runs detection only; the scene sentence and speech need a Hailo-10H |
| Download says Hailo's server has no file for your version | Hailo publishes models for selected versions; install a HailoRT version that has them |
| Scene sentences never appear | Open the **NPU log**: it says whether the model loaded or why it failed. Also check that the model shows **In use** and that `g++` is installed; if MBL could not build its bridge to HailoRT, the log says that too |
| NPU log: "does not fit in the board's memory" | The model is too large next to what else uses the board (Frigate, Whisper, a language model). Use a 2B model, or free the board |
| Frigate stops detecting after an upgrade | Frigate's image uses another HailoRT version than the driver; update the image |
| Frigate says "Failed to connect to server" or "unsupported Hailo architecture: None" | The board has no free connections. Turn off **Let MBL use the NPU** for a moment, restart Frigate, and check that no test programs are left running |
| `hailort.log` cannot be written ("Permission denied" in the MBL log) | HailoRT writes its log in the working directory. Since 1.4.3 the service runs in `/var/lib/mbl`; with an older unit add `WorkingDirectory=/var/lib/mbl` to `mbl.service` |
| `hailort.service` restarts over and over (`journalctl -u hailort.service`) | It is a HailoRT 4 leftover. With HailoRT 5: `sudo systemctl disable --now hailort.service` |
| A model download fails | Hailo's server must have the model for your version; check the Pi's internet connection and try again |
| The assistant test says the model "does not support tools" | Small NPU models often cannot; the assistant still answers but cannot search the library |
| Scene sentences fail while the assistant runs on the NPU | The board is out of memory, see *Memory on the board* |

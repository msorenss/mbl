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

On Windows or a PC without a Hailo, MBL has no NPU path yet. The assistant itself can still run
on the graphics card through a local model server such as Ollama, see
[AI Watch Companion](ai-companion.md).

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
so it does not fit next to Whisper or a Hailo-Ollama model. On a Pi 5 running Frigate's detector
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

- **Hardware** shows the NPU's temperature and load, and the self-test includes an NPU run.
- In the player chat, turn on **Screenshots to the AI** (or just ask the built-in companion what
  is going on): the context then includes what is on screen. The first scene sentence takes
  about 45 seconds while the model loads; after that 6–11 seconds per frame on a Raspberry Pi 5.
- **Talk** in a chat should say "Speech is recognized on this server" in its tooltip.
- **Hardware → AI models for the NPU → NPU log** shows what the models do, newest first: the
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
- **Let MBL use the NPU** on the Hardware page turns it off completely; MBL then releases
  everything at once and the companion works from dialogue and metadata only. Turn it off if
  Frigate needs the board to itself.
- The Hardware page shows what MBL has loaded right now, how many frames, descriptions and
  transcriptions it has done since it started and the last problem, so you can see whether the
  NPU is doing anything useful.

Keep Frigate's image on the same HailoRT version as the system. The Hailo-10H has 8 GB of its own
memory; Frigate's YOLO, the scene model and Whisper fit together, a large language model as well
usually does not.

## The assistant on the NPU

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

## Language models with Hailo-Ollama

On a Hailo-10H the built-in assistant can run on the board too, without a cloud service.
Hailo-Ollama is Hailo's small model server: it speaks the same language as Ollama (and the
OpenAI-style `/v1/chat/completions`), but runs models compiled for the Hailo-10H. The models are
small (1–2 billion parameters): good for short answers and summaries, weaker at long
conversations and at searching the library with tools. Try it; if the answers are not good
enough, a cloud provider or Ollama on a PC is the better assistant.

Hailo-8 / 8L boards cannot run these models.

### Install Hailo-Ollama

Hailo-Ollama comes in the package `hailo-gen-ai-model-zoo`, which must have **the same version as
HailoRT** (`hailortcli --version`). Check what you have:

```bash
dpkg -l | grep -E "hailort|h10-hailort|hailo-gen-ai"
```

All lines must show the same version, for example `5.4.0`.

**If you installed HailoRT from Raspberry Pi's repository** (`hailo-h10-all`), it has
no package for the model zoo (checked in December 2026). Get the package for your version, for
example 5.1.1, from Hailo as below.

**If you installed HailoRT yourself from Hailo's Developer Zone** (a newer version than Raspberry
Pi packages, as for Frigate's `hailo-frigate-h10` image), download the model zoo from the same place:

1. Sign in at Hailo's Developer Zone, open the software downloads and filter on the Hailo-10H,
   your HailoRT version and `arm64` (for a Raspberry Pi 5). The package is listed as the GenAI
   model zoo.
2. Download `hailo-gen-ai-model-zoo_<version>_arm64.deb` (for example
   `hailo-gen-ai-model-zoo_5.4.0_arm64.deb`).
3. Install it from the folder you downloaded it to:

```bash
sudo apt install ./hailo-gen-ai-model-zoo_5.4.0_arm64.deb
```

4. Stop apt from replacing it with Raspberry Pi's older version on the next upgrade:

```bash
sudo apt-mark hold hailo-gen-ai-model-zoo hailort h10-hailort-pcie-driver
```

(Use `sudo apt-mark unhold …` when you upgrade on purpose, see below.)

Check that the program is there:

```bash
hailo-ollama --help
```

The package installs `/usr/bin/hailo-ollama` and a list of the models Hailo offers in
`/usr/share/hailo-ollama/models/manifests`. It does not install a service and does not download
any models.

### Start it from MBL

Open **Administration → AI → Engines & models → Language models on the NPU**. With the package installed MBL
shows **Stopped** and a **Start** button. **Start**:

- runs `hailo-ollama` as the `mbl` user on `127.0.0.1:8000` (only reachable from the Pi itself),
- shares the board with Frigate and MBL's own models (`HAILO_OLLAMA_VDEVICE_GROUP_ID=SHARED`),
- keeps its downloaded models under `/var/lib/mbl/hailo-ollama`, next to MBL's database, so they
  are not mixed with anything else on the Pi,
- starts it again when MBL restarts, until you press **Stop**.

Turning off **Let MBL use the NPU** stops Hailo-Ollama too.

Then **Download** a model. Each is about 1.5–2.5 GB and comes from Hailo's server; MBL shows the
progress. A good first choice is `qwen2.5:1.5b`; `qwen3:1.7b` answers a little better and more
slowly, `llama3.2:1b` is the fastest. **Remove** deletes a model again.

### Use it for the assistant

Open **Administration → AI → Assistant**:

1. **Provider:** Hailo-Ollama.
2. **Address:** the one the Hardware page shows, normally `http://127.0.0.1:8000/v1`.
3. **Model:** **Fetch models** and pick the one you downloaded, for example `qwen2.5:1.5b`.
4. **Test connection**, then turn the assistant on.

The first answer after a pause takes longer while the model loads onto the board (tens of
seconds); after that answers start in a few seconds.

If the test says the model cannot use tools, the assistant can still chat but cannot look things
up in the library for you; a larger model elsewhere can.

### If you already run Hailo-Ollama yourself

MBL starts nothing if something already answers on `127.0.0.1:8000`: it uses that one, shows it
as **Running** and has no **Stop** button for it. That is the way to go if you want your own
settings, for example a systemd service:

```ini
# /etc/systemd/system/hailo-ollama.service
[Unit]
Description=Hailo-Ollama
After=network.target

[Service]
User=mbl
Environment=OLLAMA_HOST=127.0.0.1:8000
Environment=HAILO_OLLAMA_VDEVICE_GROUP_ID=SHARED
Environment=HOME=/var/lib/mbl/hailo-ollama
WorkingDirectory=/var/lib/mbl/hailo-ollama
ExecStart=/usr/bin/hailo-ollama
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
```

```bash
sudo systemctl enable --now hailo-ollama
```

Keep `127.0.0.1:8000`: MBL looks there. `HAILO_OLLAMA_VDEVICE_GROUP_ID=SHARED` is what lets it run
next to Frigate; leave it out and Hailo-Ollama may take the board for itself.

### Next to an ordinary Ollama

An ordinary Ollama (for example in Docker on port `11434`) does not use the Hailo board and does
not get in the way: the two use different ports. In the assistant settings, the **Ollama** preset
points to `11434` and runs on the processor, the **Hailo-Ollama** preset to `8000` and runs on the
NPU. Pick one.

### Memory on the board

The Hailo-10H has 8 GB of its own memory. Frigate's YOLO, MBL's scene model (Qwen2-VL, about
3.3 GB) and Whisper fit together; a language model on top usually does not. Hailo-Ollama loads its
model when the first question comes, and while it is loaded MBL's scene sentences can fail with
an out-of-memory error in the log (and the other way round). Choose what matters most to you:

- Assistant on the NPU: use Hailo-Ollama and let the companion work without scene sentences (or
  remove Qwen2-VL on the Hardware page).
- Scene sentences: keep Qwen2-VL and run the assistant elsewhere; press **Stop** for Hailo-Ollama.

## Upgrading HailoRT

Upgrade everything together, in this order:

1. Stop Frigate and MBL: `sudo systemctl stop mbl`.
2. Install the new driver, HailoRT and (if you use it) `hailo-gen-ai-model-zoo` packages of the
   same version (`sudo apt-mark unhold` first if you held them), then reboot.
3. Update Frigate's image to the same HailoRT version.
4. In MBL, **Remove** the old models and **Download** them again: models are built for one
   HailoRT version. The same goes for Hailo-Ollama's models.
5. Start MBL again.

## Troubleshooting

| What you see | What to do |
|---|---|
| "No Hailo NPU was found" | Check that `lspci` lists a Hailo board and that PCIe is on; a Hailo-10H then appears as `/dev/h1x-0`, a Hailo-8 as `/dev/hailo0`. Reboot after installing the driver |
| "HailoRT is not installed" | Run the command the page shows; `hailortcli --version` must work |
| "These models need a Hailo-10H" | A Hailo-8 runs detection only; the scene sentence and speech need a Hailo-10H |
| Download says Hailo's server has no file for your version | Hailo publishes models for selected versions; install a HailoRT version that has them |
| Scene sentences never appear | Open the **NPU log**: it says whether the model loaded or why it failed. Also check that the model shows **In use** and that `g++` is installed; if MBL could not build its bridge to HailoRT, the log says that too |
| NPU log: "does not fit in the board's memory" | The model is too large next to what else uses the board (Frigate, Whisper, Hailo-Ollama). Use a 2B model, or free the board |
| Frigate stops detecting after an upgrade | Frigate's image uses another HailoRT version than the driver; update the image |
| Frigate says "Failed to connect to server" or "unsupported Hailo architecture: None" | The board has no free connections. Turn off **Let MBL use the NPU** for a moment, restart Frigate, and check that no test programs are left running |
| `hailort.log` cannot be written ("Permission denied" in the MBL log) | HailoRT writes its log in the working directory. Since 1.4.3 the service runs in `/var/lib/mbl`; with an older unit add `WorkingDirectory=/var/lib/mbl` to `mbl.service` |
| `hailort.service` restarts over and over (`journalctl -u hailort.service`) | It is a HailoRT 4 leftover. With HailoRT 5: `sudo systemctl disable --now hailort.service` |
| Hardware page says "Hailo-Ollama is not installed" | Install `hailo-gen-ai-model-zoo` of your HailoRT version (see above); `hailo-ollama --help` must work |
| **Start** says "MBL may not use the NPU" | Turn on **Let MBL use the NPU** first |
| **Start** says it "did not start" or "did not answer after starting" | Something else holds port 8000 (`ss -ltnp` lists who listens on `:8000`), or the model zoo and HailoRT versions differ. MBL shows what `hailo-ollama` said, on the page and in the NPU log |
| A model download fails | Hailo's server must have the model for your version; check the Pi's internet connection and try again |
| The assistant test says the model "does not support tools" | Small NPU models often cannot; the assistant still answers but cannot search the library |
| Scene sentences fail while the assistant runs on the NPU | The board is out of memory, see *Memory on the board* |

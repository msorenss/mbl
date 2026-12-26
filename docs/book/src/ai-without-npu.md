# AI without a Hailo NPU (Windows and PCs)

On a Raspberry Pi with a Hailo-10H the NPU describes the scene for the companion, finds people
and objects in the frame and turns speech into text. A server without a Hailo board, usually a
Windows PC with a graphics card, does the same jobs with three other engines:

| Job | With a Hailo NPU | Without one |
|---|---|---|
| A sentence about the scene | Qwen2/3-VL on the NPU | A vision model in **Ollama** |
| People and objects | YOLO on the NPU | YOLO11s through **ONNX Runtime** (DirectML on Windows) |
| Speech to text (Talk) | Whisper on the NPU | **whisper.cpp** |
| Reading aloud | Piper | Piper (same on every platform) |

The NPU is always used first when MBL may use it and has the model, so nothing changes on a Pi.
Everything is set up under **Administration → AI → Engines & models → AI without an NPU**, which also shows
which engine does each job right now.

## Scene sentences with Ollama

1. Install [Ollama](https://ollama.com) on the server (or another computer on the LAN).
2. Under **Administration → AI → Engines & models → AI without an NPU**, check **Address** (it defaults to the assistant's Ollama, otherwise
   `http://127.0.0.1:11434`).
3. Under **Vision models**, pick a model and press **Install**. MBL asks Ollama to download it and
   shows the progress; the first model you install becomes the scene model. **Use** switches to
   another installed model, **Remove** deletes it from Ollama.

Each model shows its download size and about how much graphics memory it needs, and, when
Ollama runs on the server itself, whether that fits the card MBL found:

| Badge | Meaning |
|---|---|
| **Fits** | Fits with at least 1 GB to spare for the desktop and transcoding. |
| **Tight** | Fits only just. Transcoding or another program can push part of it onto the processor. |
| **Too big** | Ollama runs part of it on the processor; a sentence then takes many seconds. |

**Recommended** marks the largest model that fits with room to spare (on an 8 GB RTX 4060: the
4B models; the 7–8B models are tight). The estimates assume a 4096-token context. Once a model has
described a frame, its row shows what it really uses and how much of it is on the graphics card,
as Ollama reports it; other models Ollama has loaded (the assistant's, say) are listed too, since
they share the card. Where Ollama runs on another computer, MBL cannot see that computer's card,
so only the loaded figures are shown.

| Model | Download | Graphics memory (about) |
|---|---|---|
| Qwen3-VL 2B (`qwen3-vl:2b-instruct`) | 1.9 GB | 3.5 GB |
| Qwen3-VL 4B (`qwen3-vl:4b-instruct`) | 3.3 GB | 5 GB |
| Gemma 3 4B (`gemma3:4b`) | 3.4 GB | 5.5 GB |
| Qwen2.5-VL 7B (`qwen2.5vl:7b`) | 6.0 GB | 8 GB |
| Qwen3-VL 8B (`qwen3-vl:8b-instruct`) | 6.2 GB | 8.2 GB |
| Gemma 3 12B (`gemma3:12b`) | 8.2 GB | 11 GB |
| Qwen3-VL 30B-A3B (`qwen3-vl:30b-a3b-instruct`) | 20 GB | 22 GB |

Any other vision model you pull yourself (`ollama pull …`) can still be typed in **Vision model**
or picked with **Fetch models**.

MBL sends the frame (at most 768 px wide) with the same question the NPU gets and keeps the
model loaded for 15 minutes. Frames never leave your network unless Ollama runs elsewhere.
**Turn off** stops scene sentences without the NPU.

## Objects with ONNX Runtime

Press **Install** on **ONNX Runtime with DirectML** (about 215 MB: Microsoft's ONNX Runtime 1.24
and DirectML 1.15 from NuGet) and on **YOLO11s** (38 MB, AGPL-3.0 like MBL). DirectML runs YOLO on
any DirectX 12 card (NVIDIA, AMD, Intel, integrated graphics too); without one ONNX Runtime uses the
processor. On Linux PCs the plain ONNX Runtime (processor) is installed instead. You can put your
own YOLOv8/YOLO11 `.onnx` export in the `ai/models` folder next to the database.

The objects show up for the companion (`2 person`, `cup`) and in scene search, exactly as with
the NPU. **Find objects with ONNX Runtime** turns it off.

## Speech to text with whisper.cpp

On Windows press **Install** on **whisper.cpp** (MBL takes the Vulkan build from the latest
GitHub release when there is one, otherwise the processor build) and on **Whisper Base**
(148 MB) or **Whisper Small** (488 MB, more accurate, slower), and choose the **Speech model**.
On Linux install `whisper-cli` from your distribution or build whisper.cpp; MBL finds it on
`PATH` or in `ai/whisper`. Talk in the chats then uses the server instead of the browser.

## Sharing the graphics card with transcoding

Transcoding comes first. While every NVENC slot is busy, scene sentences and object detection on
the card pause (the page shows **Paused while transcoding**) and the companion uses dialogue and
metadata, like on a Pi when Frigate needs the NPU. Speech is never paused, because someone is
waiting for the answer.

## Where things are

Everything lives in `ai/` next to the database (`C:\ProgramData\MBL\ai` on Windows,
`/var/lib/mbl/ai` on Linux): `onnxruntime/`, `models/` (YOLO and the `ggml` models) and
`whisper/`. **Remove** deletes a part; a loaded ONNX Runtime library is released when MBL
restarts.

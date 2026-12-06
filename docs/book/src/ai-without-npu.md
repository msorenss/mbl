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
Everything is set up under **Administration → Hardware → AI without an NPU**, which also shows
which engine does each job right now.

## Scene sentences with Ollama

1. Install [Ollama](https://ollama.com) on the server (or another computer on the LAN) and pull a
   vision model, for example `ollama pull qwen2.5vl:7b` (Apache-2.0) or `gemma3:4b`. On an RTX 4060
   the 7B model fits next to NVENC transcoding.
2. On the Hardware page, check **Address** (it defaults to the assistant's Ollama, otherwise
   `http://127.0.0.1:11434`), press **Fetch models**, pick the vision model and **Save**.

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

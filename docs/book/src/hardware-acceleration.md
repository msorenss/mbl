# Hardware Acceleration & Transcoding

When a video has to be converted, MBL can use the graphics card instead of the processor.

> **The self-test decides.** MBL converts on the processor until the hardware has passed the self-test, and then uses the
> best encoder that passed.
>
> - **Since 3.2.1** the server runs the test by itself, once, about a minute after it starts, if nobody has run it. If the
>   hardware does not pass, MBL stays with the processor and tries again only when FFmpeg or the driver has changed.
> - **In 3.2.0 and earlier** an administrator has to press **Run self-test** under **Administration → Hardware & transcoding**.
>
> In every version, press **Run self-test** yourself after changing the graphics card.

## What MBL can use

| Platform | Decoders | Encoders | HDR Tone Mapping | Driver Requirement |
|---|---|---|---|---|
| **Linux (Intel)** | VAAPI / QSV (H.264, HEVC, AV1) | QSV / VAAPI | On the graphics card (VAAPI or QSV) | `intel-media-va-driver-non-free` |
| **Linux (NVIDIA)** | NVDEC (H.264, HEVC, AV1) | NVENC | On the card with CUDA, when FFmpeg has it | NVIDIA's own driver, as new as FFmpeg's NVENC asks for |
| **Raspberry Pi 5** | HEVC (V4L2 / DRM) | None: x264 on the processor | On the processor | Kernel 6.6+ default V4L2 drivers |
| **Windows** | D3D11VA, QSV, NVDEC | NVENC, QSV, AMF | On the card with QSV; otherwise see below | The card maker's own driver |

On a Raspberry Pi (and other ARM boards) every re-encode is x264 on the CPU, as the
Pi 5 has no video encoder. MBL uses the `superfast` preset with CRF 23 there instead
of `veryfast` with CRF 21: measured on a Pi 5 with Frigate running, it encodes 1080p
scaled to 1280 px at 1.08× real time instead of 0.91×, at the same picture quality
(PSNR) and about 12 % more bits. Other machines keep `veryfast`.

HDR to SDR with NVENC uses `tonemap_cuda` on the card when FFmpeg has it. The FFmpeg
that ships with the Windows packages (Gyan's essentials build) has no `tonemap_cuda`,
libplacebo or OpenCL, so there MBL scales on the card (`scale_cuda`), downloads the
frames, tone maps them with zscale (Hable) on the processor and uploads them again for
NVENC. HDR and Dolby Vision titles then keep their colours instead of looking pale; a
4K title that is not scaled down costs the most processor time.

## Hardware Capabilities Self-Test

The self-test converts a short clip with each encoder and shows which ones work. Run it with **Run self-test** on **Administration → Hardware & transcoding**, `POST /api/v1/hw/test`
or the MCP tool `run_hw_selftest`. A new run replaces earlier results. When an NVENC
test fails because the NVIDIA driver is too old for the bundled FFmpeg, the page shows
the installed and the required driver version.

The results are kept until the next run.

## Quality levels

When a stream has to be re-encoded, MBL picks the quality from the client's
profile, the bitrate you chose and the encoder:

- In the web player, an H.264 software encode on an x86_64 server with at least
  four logical CPUs offers two synchronised HLS levels (at most 720p), and the
  player switches between them by bandwidth and dropped frames. Otherwise there
  is one level.
- Named Cast profiles can get two levels when the server has a GPU encoder that
  passed the self-test and two free encode slots.
- Without a GPU encoder (for example a Raspberry Pi 5, which has no H.264
  encoder), a re-encode is at most 1280 px wide, and Cast at most 720p, so the
  first segment is ready in time.

Direct play and remuxing (copying the video into a new container) are always
preferred when the client can play the codec.

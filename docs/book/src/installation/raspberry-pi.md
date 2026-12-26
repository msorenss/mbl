# Raspberry Pi 5

MBL is developed on a **Raspberry Pi 5**, and runs there next to Frigate and Home Assistant.

The Pi 5 has no video encoder. Films your device can play are sent as they are, which costs the Pi
little. When a film has to be converted, the processor does it, and one film in 1080p takes about all
the Pi can give. See [Hardware acceleration](../hardware-acceleration.md#quality-levels).

## Hardware Prerequisites & Recommendations

1. **Power Supply:** Official Raspberry Pi 27W USB-C Power Supply (delivers 5V @ 5A with active PD negotiation).
2. **Cooling:** an active cooler, so the Pi does not slow down while it converts video.
3. **Storage:** NVMe SSD via Raspberry Pi M.2 HAT+ (artwork, seek previews and the database are much quicker than on an SD card).
4. **NPU Accelerator (Optional):** a Hailo-8 or Hailo-10H, for example an AI HAT+, finds people and objects in the picture. The Hailo-10H can also describe scenes and turn speech into text.

## Pi 5 Specific Optimizations

- **HEVC decoding:** the Pi 5 decodes HEVC in hardware, which MBL uses when FFmpeg supports it.
- **Transcoding in memory:** with at least 4 GB of RAM, MBL writes transcoding segments to `/run/mbl/transcode` (tmpfs, made by `RuntimeDirectory=mbl` in the service unit and cleared when MBL stops) instead of the disk, capped at a quarter of the RAM and half of the free space there. This spares the SD card and keeps it free for the database. A `transcode_dir` set in the configuration is used as is.
- **Sharing the SD card:** if Frigate or another recorder writes to the same SD card, the card can stall for seconds and MBL waits with it. MBL keeps settings in memory and its database connections open, but the real fix is to put recordings, or MBL's `/var/lib/mbl`, on an NVMe or USB SSD.
- **Thermal & Voltage Guard:** Built-in telemetry samples `/sys/class/thermal/thermal_zone0/temp` and `vcgencmd get_throttled`. While the Pi is slowed down by heat or low voltage, MBL waits with background work.

## Installing

Install Raspberry Pi OS (64-bit, Bookworm or later), add MBL's APT repository
and install `mbl`, as described in [Debian & Ubuntu](linux.md):

```bash
curl -fsSL https://msorenss.github.io/mbl/apt/mbl-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/mbl-archive-keyring.gpg > /dev/null
curl -fsSL https://msorenss.github.io/mbl/apt/mbl.list \
  | sudo tee /etc/apt/sources.list.d/mbl.list > /dev/null
sudo apt update
sudo apt install mbl
```

MBL then updates with the rest of the system (`sudo apt update && sudo apt upgrade`).
The `mbl_<version>-1_arm64.deb` from the
[latest release](https://github.com/msorenss/mbl/releases/latest) also works. For a Hailo NPU, follow
[Setting up a Hailo NPU](../hailo-setup.md).

The repository also has a `pi-gen` stage (`packaging/pi-gen`) for building a
ready-made OS image with MBL, but such images are not published with the
releases yet.

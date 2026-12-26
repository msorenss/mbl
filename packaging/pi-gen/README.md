# MBL OS Image (`pi-gen` Stage, M5.11)

This directory contains the `stage-mbl` stage for [RPi-Distro/pi-gen](https://github.com/RPi-Distro/pi-gen) to build a ready-to-flash 64-bit Raspberry Pi 4 / Pi 5 **MBL OS** image.

> **No such image is published**, and building it is not part of the releases. The tried way is Raspberry Pi OS
> with MBL's APT repository, see [the handbook](../../docs/book/src/installation/raspberry-pi.md).

## Included Features
- **Zero-keyboard first boot:** advertises `http://mbl.local:8420` via `avahi-daemon` mDNS and opens in MBL's setup wizard.
- **Pre-installed packages:** `mbl` (from the APT repository), `ffmpeg`, `chromium`, `cage`, `udisks2`, and the signed MBL APT repository itself (`/etc/apt/sources.list.d/mbl.list`).
- **Appliance Mode (optional):** enable `systemctl enable --now mbl-tv.service` to boot directly into MBL's TV mode: `mbl-tv` opens `/tv` in Chromium full screen inside the `cage` kiosk compositor (no desktop needed). The `mbl` package does not contain `mbl-tv` yet: build it with `cargo build --release -p mbl-tv` and put it in `/usr/bin` first.
- **SD-Card Longevity & Streaming Tuning:**
  - `99-mbl-bbr.conf`: enables TCP BBR congestion control and `fq` packet scheduler.
  - `journald-mbl.conf`: configures `Storage=volatile` (64 MB RAM cap).
  - `log2ram` support for `/var/log`.
  - Automatic `/run/mbl/transcode` tmpfs (capped at 25% of RAM on 4 GB / 8 GB Pi boards).

MBL Media Server for Linux (v3.6.4)
====================================

This archive contains mbl-server, mbl-cli, mbl-tray, mbl-tv, mbl-worker and
mbl-node with the web UI embedded in the server binary. mbl-tray shows MBL's icon in a desktop
tray (StatusNotifierItem) and "mbl-tray --open" opens MBL in the browser. mbl-tv
opens TV mode full screen and needs Chromium or Chrome. Match
x86_64 or arm64 to your machine.

Built on Debian 12 (Bookworm), so glibc 2.36 or newer is needed. MBL also needs
FFmpeg and FFprobe, which are not in this archive: install the "ffmpeg" package of
your system. MBL is developed with FFmpeg 7.

Quick start:
  ./mbl-server --data-dir ./data
Then open http://localhost:8420 to create the first administrator.

Keep the data directory when upgrading. Stop the old server before replacing
binaries. Debian packages are also available for systemd installation.

Handbook, with pairing of workers and storage nodes:
https://github.com/msorenss/mbl/blob/main/docs/book/src/SUMMARY.md

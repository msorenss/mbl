# Distributed Nodes & Transcode Workers

A small server such as a Raspberry Pi 5 can let another computer do the heavy work, and play media that is stored on another computer. One small program, the **storage node** (`mbl-node`), does both: it shares folders, and it converts video when you turn that on. There is also a program for converting only, [`mbl-worker`](#mbl-worker-converting-only), which is set up in a terminal.

## Let another computer convert video

1. [Install the program](#install-it) on a computer with a graphics card or a fast processor.
2. In MBL, open *Administration → Hardware & transcoding → Workers & nodes*, choose **Add computer** and press **Add**. Close the folder dialog if you do not want to share anything from it.
3. Turn on **Transcoding** on the computer's card. MBL tests its graphics card first, which can take a minute. The computer then also stands under *Transcode workers*.

Turn **Transcoding** off to end it; the computer's folders stay.

How it works:

1. When playback needs a video encode and a computer with a matching encoder is free, the server hands the job over instead of encoding itself. Playback looks the same to the client. Hardware encoders (NVENC, QSV, VAAPI, AMF) go first. A computer that can only use its processor gets work when the server has no graphics card of its own.
2. The computer reads the source through a signed, expiring URL and uploads the result as it is produced. This works for films on storage nodes too. A storage node reads its own films straight from its disk, so only the result crosses the network, and its films go to it first when several computers are free.
3. If it fails, is removed or stops answering for 15 seconds, the server continues the stream itself from the next segment.
4. **Pause while gaming:** with an NVIDIA card, an idle computer whose card is at least 60 % busy shows *Paused for gaming* and gets no new jobs; new streams are encoded on the server. Running jobs continue.

The page of a film shows **Remote library** when its file is on a storage node and **Remote transcoding** when another computer is ready to convert it at the chosen quality.

A film that plays without converting is sent whole, so a slow connection to the node makes it stop to buffer. A network cable helps most. With **Transcoding** on, MBL measures the connection before the film starts when **Quality** is *Automatic*, and lets the node convert a film that is too heavy for it. You can also choose a lower quality yourself.

Not handed over: streams where the video is copied, burned-in text subtitles, Live TV and DVR.

## `mbl-worker`: converting only

> `mbl-worker` goes away in 3.7.0. Use a storage node for a new computer: its **Transcoding** switch does the same without a terminal. Workers that are already paired go on working.

For a computer that is to be set up in a terminal, or that only reaches the server over HTTPS. Create a one-time code under *Workers & nodes* → **Pair transcode worker**. It looks like `W-XXXX-XXXX`, is valid for 15 minutes and works once. Then, on a computer with the `mbl-worker` package for Debian:

```bash
sudo mbl-worker pair --config /var/lib/mbl-worker/worker.json --server http://mbl.lan:8420 --code W-7K3M-QX9P
sudo systemctl restart mbl-worker
```

On Windows, in PowerShell as administrator, in the folder with `mbl-worker.exe` and the bundled `ffmpeg.exe`:

```powershell
.\mbl-worker.exe pair --server https://mbl.example.com:8443 --code W-7K3M-QX9P --name "Gaming PC"
.\mbl-worker.exe run
```

The configuration is stored in `%ProgramData%\MBL\worker.json` unless `--config` says otherwise, and holds the worker's key. `run` accepts `--max-jobs`, `--ffmpeg`, `--work-dir` and `--pause-while-gaming false`.

**Wake-on-LAN:** a worker paired with `--mac 00:1A:2B:3C:4D:5E` gets a **Wake** button, which sends a magic packet on the server's networks (also over MCP). The server does not wake computers by itself.

## Storage Nodes (`mbl-node`)

A storage node shares media folders on another machine (Windows or Linux) with the MBL server.
Each folder gets a library of its own in MBL, named `<folder> (<node>)`, or goes into one you already
have, with metadata, watch state and permissions like any other library. Files stay on the node; the server reads them
through the node when someone watches.

### Install it

Install the node on the computer that has the files. It needs no settings and runs in the background,
also after a restart.

- **Windows:** download `mbl-node-…-windows-x86_64.msi` from the [releases](https://github.com/msorenss/mbl/releases/latest) and open it. It also opens port 8430 in the Windows firewall.
- **Raspberry Pi OS (64-bit), Debian or Ubuntu:** paste this line in a terminal once. Later versions
  come with the system's updates.
  ```bash
  curl -fsSL https://msorenss.github.io/mbl/apt/node.sh | sudo sh
  ```
- **Other Linux systems:** use the `mbl-node` archive from the releases; see *In a terminal* below.

### Add it and choose folders

1. In MBL, open *Administration → Hardware & transcoding → Workers & nodes* and choose **Add
   computer**. The computer is in the list; press **Add**.
2. Choose a folder on it and what it holds. Under **Library**, choose a new library and its name, or
   one you already have with the same kind of content: several folders, on several computers and on
   the server itself, can be in one library. The titles appear within a minute and go on coming
   while the node reads its files.
3. More folders: **Add folder** on the node's card. **Change library** moves a folder that has a
   library of its own into another one. What was watched stays, and a film both had becomes one with
   two versions. ✕ after a folder removes it and its titles from MBL, and the library too when
   nothing else is in it; no files are deleted.

The node waits to be added for an hour after it was installed or started, and only for a server on
its own network. After that, restart the computer (or the service *MBL Storage Node*, on Linux
`sudo systemctl restart mbl-node`). It waits again when it is removed in MBL. While it waits, the
first MBL server on the network that adds it gets it, so do not leave it waiting on a network you
share with strangers.

If the computer is not in the list, type its address under **It does not appear**. Guest networks and
some Wi-Fi routers keep computers from finding each other. `http://<address>:8430` in a browser says
whether the node runs and whether it waits. The server has to be reachable over plain HTTP on its
usual port from the node; otherwise use a code.

The Windows service runs as *Local System*: it reads all local and USB drives, but not network drives
(`Z:`), which belong to a signed-in person. Install the node on the computer that has the files
instead. The log is `%ProgramData%\MBL\node.log`. On Linux the service may read all folders except the
system's secrets, and the log is `journalctl -u mbl-node`.

### In a terminal

Everything can also be done by hand, for example when the server is only reachable over HTTPS:

1. **Pair:** create a code under **Add computer → It does not appear → Use a code in a terminal instead**, then on
   the node:
   ```bash
   mbl-node pair --server http://mbl.lan:8420 --code N-4HTD-82WZ
   ```
   The server (and LAN clients) reach the node at its address on the server's network, port 8430.
   Give another one with `--base-url http://192.168.1.60:8430`. On Windows the
   configuration is stored in `%ProgramData%\MBL\node.json` (run elevated); on Linux pass
   `--config /var/lib/mbl-node/node.json` (the systemd unit uses that file).
2. **Share folders:**
   ```bash
   mbl-node library add --name Movies --kind movie --path /srv/movies
   mbl-node library add --name Series --kind show  --path /srv/tv
   ```
   Kinds are `movie`, `show`, `music`, `audiobook`, `photo` and `homevideo`; folders may not
   overlap. A running node notices added and removed folders within a few seconds.
3. **Run:** `mbl-node run`, or the service. The node lists its folders,
   probes new and changed files with its own FFprobe when the server asks for them, and syncs every
   5 minutes (`--sync-minutes`). It serves files on port 8430, or the port of `--base-url`; open
   that port in the node's firewall. The node needs FFprobe, which comes with FFmpeg.

### The node's card

The node's card under *Workers & nodes* shows whether the server can reach it now, its folders, its
free space and its version:

- **Unreachable** means that the node has reported in lately but the server cannot open its address:
  a firewall, a wrong `--base-url`, or a computer that was just turned off.
- **Not connected** after a folder means that the node cannot read it, for example when a USB drive is
  unplugged. Its titles stay in MBL and play again when the drive is back.

### Address and keys

To change the address or get new keys, pair the node again with a new code. With the same `--server`
address the node keeps its libraries and what was watched. If only the server's address has changed,
change `serverUrl` in `node.json` instead. That file holds the node's keys, and only the account that
made it and administrators can read it.

### How playback works

- **Direct play** and downloads use the server's normal stream URLs; the server relays the bytes
  from the node (with range requests), so WAN and Cast clients need no access to the node.
- **Transcoding** (on the server or a transcode worker) reads the node file through a signed URL.
- **LAN handover:** `GET /api/v1/nodes/{id}/stream/handover/{itemId}` gives a signed-in client on
  the local network a signed URL straight to the node, valid for six hours. Clients elsewhere are told
  to use the server's own stream.
- Every node URL, and everything an administrator does with the node's folders from MBL, is signed by the server with a key exchanged at pairing (HMAC-SHA256, bound to the
  folder, path and expiry). The node refuses unsigned or altered requests and never serves files
  outside its shared folders, nor other files in them than media and subtitles.

Subtitle files next to a film (`Movie.en.srt`) and covers inside music files come along. Subtitles
inside a film are taken out on the node itself (from 3.6.4, with FFmpeg): the first time it reads the
whole film from its disk, and only the text goes over the network. Limits: seek
previews (trickplay), intro detection and AI features are not made for node media, pictures and NFO
files next to node media are not read, books cannot be shared from a node, and a file that is renamed
on the node is treated as removed and added. Removing a node deletes its libraries.

# Distributed Nodes & Transcode Workers

A small server such as a Raspberry Pi 5 can let another computer do the heavy work, and play media that is stored on another computer:

- **`mbl-worker`** converts video on a Windows or Linux computer with a better processor or graphics card.
- **`mbl-node`** shares media folders that are on another Windows or Linux computer.

## Pairing a worker

Create a one-time code under **Administration → Hardware & transcoding → Workers & nodes → Pair transcode worker**. The code looks like `W-XXXX-XXXX`, is valid for 15 minutes and works once. Then, on the worker computer:

```bash
mbl-worker pair --server http://mbl.lan:8420 --code W-7K3M-QX9P --name "Gaming PC"
mbl-worker run
```

On Windows, do the same in PowerShell in the folder with `mbl-worker.exe` and the bundled `ffmpeg.exe`:

```powershell
.\mbl-worker.exe pair --server https://mbl.example.com:8443 --code W-7K3M-QX9P --name "Gaming PC"
.\mbl-worker.exe run
```

1. The server gives the worker a token of its own, which only opens the worker's routes. **Remove** on the same page ends it.
2. `mbl-worker run` tests its FFmpeg encoders (NVENC, QSV, VAAPI, AMF, software) and keeps a long-poll open to the server, plus a heartbeat every 5 seconds.
3. When playback needs a video encode and a worker with a matching encoder is free, the server hands the job to the worker instead of encoding locally. The worker reads the source through a signed, expiring URL and uploads the HLS output as it is produced. Playback looks the same to the client.
4. If the worker fails, is revoked or stops responding for 15 seconds, the server continues the stream locally from the next segment.

The pair route allows 5 attempts a minute.

The configuration is stored in `%ProgramData%\MBL\worker.json` (use an elevated prompt for `pair`, or pass `--config`). `run` accepts `--max-jobs`, `--ffmpeg`, `--work-dir` and `--pause-while-gaming false`.

Not offloaded: remux/copy sessions, text subtitle burn-in, Live TV and DVR. The worker must be able to reach the server URL it was paired with.

## Wake-on-LAN & Gaming-Aware Offload

- **Wake-on-LAN (WoL):** If a worker is paired with a MAC address, an admin can send a standard magic packet (`6x 0xFF + 16x MAC`) with **Wake** on the same page or over MCP. The server does not wake workers automatically.
- **Pause-While-Gaming Guard:** With an NVIDIA GPU (`nvidia-smi`), an idle worker whose GPU is at least 60 % busy reports `paused_gaming` and receives no new jobs; new streams are encoded on the server. Running jobs continue.

## Storage Nodes (`mbl-node`)

A storage node shares media folders on another machine (Windows or Linux) with the MBL server.
Each folder appears in MBL as an ordinary library named `<folder> (<node>)`, with metadata,
watch state and permissions like any other library. Files stay on the node; the server reads them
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

1. In MBL, open *Administration → Hardware & transcoding → Workers & nodes* and choose **Add storage
   node**. The computer is in the list; press **Add**.
2. Choose a folder on it, a name and what it holds. The library appears within a minute and fills
   up while the node reads its files.
3. More folders: **Add folder** on the node's card. ✕ after a folder removes it and its
   library from MBL; no files are deleted.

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

1. **Pair:** create a code under **Add storage node → It does not appear → Use a code in a terminal instead**, then on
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

Subtitle files next to a film (`Movie.en.srt`) and covers inside music files come along. Limits: seek
previews (trickplay), intro detection and AI features are not made for node media, pictures and NFO
files next to node media are not read, books cannot be shared from a node, and a file that is renamed
on the node is treated as removed and added. Removing a node deletes its libraries.

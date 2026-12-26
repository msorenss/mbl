MBL Media Server for Windows (v3.2.0)
=====================================

MBL is a media server you run yourself: films, series, music, books, photos and
karaoke in your browser and on your TV.

Quick Start
-----------
1. FFmpeg:
   ffmpeg.exe and ffprobe.exe are included and lie next to mbl-server.exe, so there
   is nothing to install. To use another build, give its path in mbl.toml:
       [transcode]
       ffmpeg_path = "C:\\path\\to\\ffmpeg.exe"
       ffprobe_path = "C:\\path\\to\\ffprobe.exe"

   Graphics card: MBL uses it once it has passed the self-test. Since 3.2.1 the
   server runs the test by itself about a minute after the first start. You can
   run it again with "Run self-test" under Administration > Hardware &
   transcoding, for example after changing the card, its driver or FFmpeg. If FFmpeg reports an NVENC API version mismatch,
   use a driver that meets the minimum in the error or configure a compatible
   FFmpeg build using the paths above. MBL uses software encoding when no
   compatible hardware encoder passes the test.

2. Run MBL Server (Console or Windows Service):
   - Option A (Windows Background Service — Recommended):
     During the MSI installation wizard, keep "Windows Background Service (Auto-Start)"
     enabled and accept the Windows UAC prompt. If you manage the service from
     PowerShell instead, open it as administrator:
       .\mbl-server.exe service install
     To stop or remove the background service later:
       .\mbl-server.exe service stop
       .\mbl-server.exe service uninstall
   - Option B (Manual / Console Mode):
     Run mbl-server.exe from PowerShell, Command Prompt, or the Start Menu shortcut:
       .\mbl-server.exe
     To run without administrator access, extract the standalone ZIP into a folder
     you own and run it with a data directory under your user profile:
       .\mbl-server.exe --data-dir "$env:LOCALAPPDATA\MBL\data"
   - By default, MBL listens on http://localhost:8420
   - Open http://localhost:8420 in your browser to complete the setup wizard.

Tray icon and Start Menu
------------------------
mbl-tray.exe shows MBL's icon in the notification area (in colour while the
server answers, grey when it does not). Click it to open MBL; right-click it for
Administration, Server settings and Quit. "mbl-tray.exe --open" only opens MBL in
your browser. The MSI adds both to the Start Menu and, if chosen, starts the icon
at sign-in.

Configuration & Data Directories
--------------------------------
- Default data directory: %ProgramData%\MBL\data (contains database, caches, logs)
- Default configuration file: %ProgramData%\MBL\mbl.toml (optional)
- You can override configuration and data locations via CLI flags:
    .\mbl-server.exe --config C:\path\to\mbl.toml --data-dir C:\path\to\data --port 8420

Model Context Protocol (MCP)
----------------------------
MBL includes a built-in MCP server at http://localhost:8420/mcp for AI assistants.
To connect Claude Desktop, Cursor, or VS Code, generate an API token in the web UI under
Administration > AI > Agents & MCP.

Distributed Worker and Library Node
-----------------------------------
- Create the codes in MBL under Administration > Hardware & transcoding > Workers & nodes.
- Pair a transcode worker with the server:
  .\mbl-worker.exe pair --server http://localhost:8420 --code W-XXXX-XXXX
- Start the paired worker:
  .\mbl-worker.exe run --config worker.json
- Pair a library node (replace the URL with an address reachable by LAN clients):
  .\mbl-node.exe pair --server http://localhost:8420 --code N-XXXX-XXXX --base-url http://192.168.1.20:8430
- Start the paired node:
  .\mbl-node.exe run --config node.json

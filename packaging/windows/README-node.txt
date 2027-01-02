MBL Storage Node for Windows (v3.6.4)
======================================

mbl-node shares media folders on this PC with your MBL server. The server lists them as
ordinary libraries (named "<folder> (<node>)") and plays them; nothing is copied. The server
reads the files through this node, so this PC has to be on and reachable while you watch.

The easy way: use the installer mbl-node-...-windows-x86_64.msi instead of this archive. It
runs the node in the background and opens the firewall. Then open MBL, Administration ->
Hardware & transcoding -> Workers & nodes, choose "Add computer", and pick folders there.
"Let it convert video" on the same page puts this PC's graphics card to work for the server too.

The rest of this text is for running the node by hand. Started without step 1 and 2,
"mbl-node.exe run" waits for an hour to be added from MBL in the same way.

Requirements
------------
- MBL server 1.3.9 or later.
- ffprobe.exe next to mbl-node.exe (included in this package).
- A free TCP port the server can reach, 8430 below. Allow it in Windows Firewall:
      New-NetFirewallRule -DisplayName "MBL storage node" -Direction Inbound -Protocol TCP -LocalPort 8430 -Action Allow
  For MBL to find the node by itself, also UDP 8430:
      New-NetFirewallRule -DisplayName "MBL storage node (find)" -Direction Inbound -Protocol UDP -LocalPort 8430 -Action Allow

1. Pair with the server (elevated PowerShell, so the configuration can be written to
   %ProgramData%\MBL\node.json). Create a code in MBL under
   Administration -> Hardware & transcoding -> Workers & nodes ->
   Add computer -> It does not appear -> Use a code, then:
       .\mbl-node.exe pair --server http://<MBL-SERVER>:8420 --code N-XXXX-XXXX --name "Gaming PC"
   The server reaches this PC at its address on the same network, port 8430. When it must use
   another one, add --base-url http://<ADDRESS>:<PORT>.

2. Share folders (one per library type):
       .\mbl-node.exe library add --name Movies --kind movie --path D:\Movies
       .\mbl-node.exe library add --name Series --kind show --path D:\TV
       .\mbl-node.exe library list
   Kinds: movie, show, music, audiobook, photo, homevideo. Folders may not overlap.

3. Run the node:
       .\mbl-node.exe run
   It probes new files (the first run can take a while), syncs every 5 minutes
   (--sync-minutes) and serves files to the server on port 8430. Folders you add or remove while it
   runs count within a few seconds. Leave the window open; Ctrl+C stops the node.

Notes
-----
- A folder that cannot be read (a drive that is not connected) keeps its titles in MBL, and the
  node's card there says so.
- Files removed from a shared folder are marked missing in MBL at the next sync.
- `library remove --id <n>` stops sharing a folder; its items are marked missing at the next sync.
  Delete the library in MBL to remove them for good.
- Revoking the node in MBL removes its libraries.
- Seek previews (trickplay) are not generated for node media.
- Pairing again with the same server keeps the node's libraries and what was watched.
- node.json holds the node's keys. Only your account and administrators can read it.

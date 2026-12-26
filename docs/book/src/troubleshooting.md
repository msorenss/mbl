# Troubleshooting & Logs

## Viewing Server Logs

```bash
# On Linux with systemd:
sudo journalctl -u mbl -f

# Errors and warnings only:
sudo journalctl -u mbl | grep -E 'WARN|ERROR'
```

MBL also writes a log file per day, `mbl.<date>.log`, and keeps the last 14: in `/var/lib/mbl/logs` on
Linux and `C:\ProgramData\MBL\data\logs` on Windows. With `json = true` under `[log]` in `mbl.toml` the
lines are JSON.

**Administration → Diagnostic logs** shows the server's latest events (the last
1,000 since it started), the browser's API and playback errors and the Cast
events of the current tab, with filters, search and **Copy** as JSON. It shows no
request headers or query strings.

## Common Diagnostic Scenarios

### 1. Transcoding Fails or Falls Back to Software
- Check hardware encoder permissions (`ls -la /dev/dri` on Linux). Ensure user `mbl` is a member of the `render` or `video` group:
  ```bash
  sudo usermod -aG render,video mbl
  ```
- Press **Run self-test** under **Administration → Hardware & transcoding**. It shows which encoders work and why the others do not. MBL does not use the graphics card until it has passed this test; before version 3.2.1 the test never ran by itself.

### 2. Live TV Tuner Not Found
- Verify HDHomeRun UDP broadcast isn't blocked by host firewall:
  ```bash
  sudo ufw allow 65001/udp
  ```
- Check HDHomeRun web interface in browser (`http://<tuner-ip>/lineup.json`).

### 3. Remote Access / Tailscale Issues
- Verify Tailscale daemon socket permissions:
  ```bash
  ls -la /var/run/tailscale/tailscaled.sock
  ```
- Run **Administration → Network & remote access → Remote access → Run diagnostics**. It tells CGNAT, double NAT, a missing port forward and a wrong DNS name apart, see [Remote access](remote-access.md#network-diagnostics).

### 4. Library Folder Access & Permissions ("path is not readable")

On Linux MBL runs as a user of its own, `mbl`, without administrator rights. When a library is inside someone's home folder or on an external drive, that user must be allowed to read the folder and to pass through the folders above it.

#### Linux (Debian, Ubuntu, Raspberry Pi OS)

If storing media in your personal user directory (e.g., `/home/username/Media` or `/home/username/Downloads`):

1. **Allow `mbl` to traverse the parent home directory:**
   ```bash
   # Gives the mbl user read & execute permission to browse through your home directory:
   sudo setfacl -m u:mbl:rx /home/username
   ```

2. **Grant recursive read & execute permissions to your media directory:**
   ```bash
   # Grant access to current files:
   sudo setfacl -R -m u:mbl:rx /home/username/Media

   # Set default ACL so newly created or downloaded files automatically inherit access:
   sudo setfacl -R -d -m u:mbl:rx /home/username/Media
   ```

3. **External Disks & NAS Mounts (`/mnt` or `/media`):**
   Ensure NTFS or ext4 mount options include read permissions for non-root users:
   ```bash
   # In /etc/fstab for NTFS drives, use:
   UUID=... /media/external ntfs-3g defaults,uid=1000,gid=1000,umask=022 0 0
   ```

#### Windows

The Windows service `MblServer` runs as **LocalSystem**, which can normally read every local drive and folder, also
`C:\Users\<name>\Videos`. If a folder is refused anyway, give the system account the right to read it, in PowerShell as
administrator:

```powershell
icacls "D:\Media" /grant "*S-1-5-18:(OI)(CI)RX"
```

**Network shares** are different. Drive letters such as `Z:` belong to the person who is signed in, and the service does not
have them: use the full address, `\\nas\media`. LocalSystem also reaches the network as the computer, not as you, so a
share that asks for a user name and password refuses it. Either let the share be read without signing in, or run
`mbl-server.exe` under your own account instead of as a service.

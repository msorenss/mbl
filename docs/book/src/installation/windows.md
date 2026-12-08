# Installing on Windows

MBL provides an official **WiX-based MSI Installer** (`mbl-<version>-windows-x86_64.msi`) as well as a standalone portable `.zip` archive.

## Installation via MSI Wizard

1. Download `mbl-<version>-windows-x86_64.msi` from GitHub Releases.
2. Run the installer (prompts for Administrator elevation).
3. Walk through the interactive wizard:
   - **Destination Folder:** Choose where MBL is installed (defaults to `C:\Program Files\MBL\`, click **Change...** to pick any drive or folder).
   - **Custom Setup & Windows Service:** Choose which components to install:
     - **MBL Media Server:** Core server binary (`bin\mbl-server.exe`), Start Menu shortcuts, and Windows Firewall rules: TCP 8420 (web), TCP 8443 (HTTPS), TCP 8081 (Let's Encrypt verification), and UDP 5353 (mDNS discovery) and UDP 1900 (DLNA) on the local subnet.
     - **Windows Background Service (Auto-Start):** Registers and starts `MblServer` as an automatic Windows background service. Uncheck this option if you prefer to start `mbl-server.exe` manually in a console window.
     - **Transcode Worker (`mbl-worker.exe`):** Distributed hardware transcode worker.
     - **Federated Library Node (`mbl-node.exe`):** Remote storage node.
     - **MBL TV 10-foot Client (`mbl-tv.exe`):** an early TV client; its interface is not finished.

FFmpeg (`ffmpeg.exe`, `ffprobe.exe`, GPL-3.0, with its licence and source notice) and `mbl-cli.exe` are installed next to the server.

## Firewall rules for older installs and the ZIP

MSI packages before 1.8.1 only opened TCP 8420, so apps could not find the server by mDNS and
Let's Encrypt could not reach the verification port. Add the missing rules once from an
administrator PowerShell:

```powershell
netsh advfirewall firewall add rule name="MBL Media Server (HTTPS)" dir=in action=allow protocol=TCP localport=8443
netsh advfirewall firewall add rule name="MBL Media Server (Let's Encrypt verification)" dir=in action=allow protocol=TCP localport=8081
netsh advfirewall firewall add rule name="MBL Media Server (discovery, mDNS)" dir=in action=allow protocol=UDP localport=5353 remoteip=localsubnet
netsh advfirewall firewall add rule name="MBL Media Server (DLNA discovery)" dir=in action=allow protocol=UDP localport=1900 remoteip=localsubnet
```

The ZIP package also needs `localport=8420` for the web interface. If you changed the HTTPS
port in **Administration → Network & remote access → HTTPS**, use that port instead of 8443.

## Managing the Windows Service via CLI

You can also install, start, stop, or remove the Windows background service at any time from an Administrator PowerShell prompt:

```powershell
# Register and start MBL as an automatic Windows background service:
.\mbl-server.exe service install

# Stop or start the service:
.\mbl-server.exe service stop
.\mbl-server.exe service start

# Remove the Windows service registration:
.\mbl-server.exe service uninstall
```

## Windows Package Manager (`winget`)

```powershell
winget install msorenss.mbl
```

## Media Storage & Folder Permissions

If your library folders are stored inside a restricted Windows profile folder, ensure the service account has read permissions:

```powershell
# Run PowerShell as Administrator:
icacls "C:\Users\<Username>\Videos" /grant "*S-1-5-18:(OI)(CI)RX" /grant "NETWORK SERVICE:(OI)(CI)RX"
```

Dedicated secondary drives (e.g. `D:\Media`) typically inherit read access for system services automatically.

## Hardware Acceleration on Windows

- **Intel:** QuickSync Video (QSV) via Intel Graphics Driver.
- **NVIDIA:** NVENC / NVDEC via GeForce / RTX Driver.
- **AMD:** Advanced Media Framework (AMF) via Radeon Adrenalin Driver.
- **DirectX 11:** Direct3D11 Video Acceleration (D3D11VA) for native DXVA decoding.

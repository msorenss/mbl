# Installing on Debian & Ubuntu Linux

## Installing from the MBL APT repository (recommended)

Raspberry Pi OS (64-bit), Debian and Ubuntu on `arm64` and `amd64` can install
MBL from its signed APT repository. FFmpeg comes along, and new versions arrive
with the rest of the system's updates:

```bash
sudo install -d -m 0755 /usr/share/keyrings
curl -fsSL https://msorenss.github.io/mbl/apt/mbl-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/mbl-archive-keyring.gpg > /dev/null
curl -fsSL https://msorenss.github.io/mbl/apt/mbl.list \
  | sudo tee /etc/apt/sources.list.d/mbl.list > /dev/null
sudo apt update
sudo apt install mbl
```

Later: `sudo apt update && sudo apt upgrade`. The database is migrated when the
server starts. The worker and storage node are `mbl-worker` and `mbl-node`. The
repository keeps the three newest releases, so `sudo apt install mbl=<version>-1`
can go back one or two versions.

## Installing a downloaded `.deb` package

Download the package for your architecture from the
[latest GitHub release](https://github.com/msorenss/mbl/releases/latest) and
install it with apt, which also installs FFmpeg:

```bash
# x86_64:
sudo apt install ./mbl_<version>-1_amd64.deb

# ARM64 (Raspberry Pi 5 and similar):
sudo apt install ./mbl_<version>-1_arm64.deb
```

Upgrading works the same way with a newer package. `SHA256SUMS` in the release
lists the checksums. The worker and storage node have their own packages
(`mbl-worker_…`, `mbl-node_…`), and every program is also published as a
`.tar.gz` archive.

## Applications menu and tray icon

On a desktop (Raspberry Pi OS with its panel, KDE, Xfce, GNOME with the AppIndicator
extension, …) the package adds:

- **MBL** in the applications menu (Sound & Video): opens MBL in the browser
  (`mbl-tray --open`); its right-click actions open **Administration** or show the tray icon.
- **The tray icon** (`mbl-tray`), started at sign-in through
  `/etc/xdg/autostart/mbl-tray.desktop`. It is in colour while the server answers and grey when
  it does not, with the version in its tooltip (it checks every 10 seconds). Click it to open
  MBL; its menu has **Administration**, **Server settings** and **Quit tray icon**.

The tray icon uses the StatusNotifierItem standard; on a desktop without a tray it gives up
after 90 seconds and the menu entry still works. It reads the port (and a single bind address)
from `/etc/mbl/mbl.toml`; `mbl-tray --url http://other-host:8420` points it at another server.
To stop it starting at sign-in, add `Hidden=true` to a copy in `~/.config/autostart/mbl-tray.desktop`.

## Systemd Service Management

The installer registers and enables the `mbl.service` systemd unit running under the dedicated unprivileged system user `mbl`:

```bash
# Check service status
sudo systemctl status mbl

# View real-time logs
sudo journalctl -u mbl -f

# Configuration file location:
/etc/mbl/mbl.toml (optional; defaults are used without it)

# Application data & SQLite database:
/var/lib/mbl/
```

## Media Storage & Folder Permissions

The `mbl` service account needs read and search access to your media folders. If you keep media inside your personal home directory (e.g. `/home/username/Downloads` or `/home/username/Media`):

```bash
# Allow mbl to browse into your home directory:
sudo setfacl -m u:mbl:rx /home/$USER

# Grant recursive read access to your media directory and future files:
sudo setfacl -R -m u:mbl:rx /home/$USER/Media
sudo setfacl -R -d -m u:mbl:rx /home/$USER/Media
```

See [Troubleshooting](../troubleshooting.md#4-library-folder-access--permissions-path-is-not-readable) for more details.

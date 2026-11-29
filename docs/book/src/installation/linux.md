# Installing on Debian & Ubuntu Linux

## Installing the `.deb` package

Download the package for your architecture from the
[latest GitHub release](https://github.com/msorenss/mbl/releases/latest) and
install it with apt, which also installs FFmpeg:

```bash
# x86_64:
sudo apt install ./mbl_1.4.4-1_amd64.deb

# ARM64 (Raspberry Pi 5 and similar):
sudo apt install ./mbl_1.4.4-1_arm64.deb
```

Upgrading works the same way with a newer package; the database is migrated
when the server starts. `SHA256SUMS` in the release lists the checksums. The
worker and storage node have their own packages (`mbl-worker_…`, `mbl-node_…`),
and every program is also published as a `.tar.gz` archive.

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

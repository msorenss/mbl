# MBL APT repository (`packaging/apt`, M5.12)

A signed APT repository on GitHub Pages, so Raspberry Pi OS (64-bit), Debian and Ubuntu on
`arm64` and `amd64` install and update MBL with `apt`:

```
https://msorenss.github.io/mbl/apt   suite "stable", component "main"
```

- `build-apt-repo.sh <deb-dir> <out-dir>` writes the repository (pool, `Packages`, `Release`,
  `InRelease`, `Release.gpg`, the public key `mbl-archive-keyring.gpg`, `mbl.list`) and checks
  the signatures with `gpgv` against the published key.
- `mbl.list` is the sources line (also used by the pi-gen image).
- `index.html` is the repository's landing page with the install commands.
- `node.sh` adds the repository and installs only `mbl-node`; MBL's web app shows the command.
- `.github/workflows/pages.yml` builds it after every successful Release workflow (and on
  changes here or a manual run) from the `.deb` files of the 3 newest releases, together with
  the Cast receiver, and deploys the whole Pages site. Without the `APT_SIGNING_KEY` secret the
  repository is left out and the run warns.

## Installing (users)

```bash
sudo install -d -m 0755 /usr/share/keyrings
curl -fsSL https://msorenss.github.io/mbl/apt/mbl-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/mbl-archive-keyring.gpg > /dev/null
curl -fsSL https://msorenss.github.io/mbl/apt/mbl.list \
  | sudo tee /etc/apt/sources.list.d/mbl.list > /dev/null
sudo apt update
sudo apt install mbl          # also: mbl-worker, mbl-node
```

## The signing key (maintainer, once)

The key lives only in the repository secret `APT_SIGNING_KEY`; it is never committed. Make it
on your own computer (Linux, macOS or WSL with GnuPG 2.2+), in a throwaway keyring:

```bash
export GNUPGHOME="$(mktemp -d)"
gpg --batch --passphrase '' --quick-gen-key "MBL APT repository <dev@mbl.media>" ed25519 sign never
FPR=$(gpg --list-secret-keys --with-colons | awk -F: '/^fpr/ { print $10; exit }')
echo "$FPR"

# Store the private key as the secret (GitHub CLI; or paste the output of the first
# command into Settings → Secrets and variables → Actions → New repository secret).
gpg --armor --export-secret-keys "$FPR" | gh secret set APT_SIGNING_KEY --repo msorenss/mbl

# Keep an offline backup of the private key and of the revocation certificate, then wipe.
gpg --armor --export-secret-keys "$FPR" > mbl-apt-signing-key.asc
cp "$GNUPGHOME/openpgp-revocs.d/$FPR.rev" mbl-apt-signing-key.rev
rm -rf "$GNUPGHOME"
```

The key has no passphrase because only the workflow uses it, and it never expires so installed
systems keep updating. Changing the key later means every user must fetch the new
`mbl-archive-keyring.gpg`, so keep the backup.

After the secret is set, run **Actions → Pages → Run workflow** once (or push the next release
tag) and check `https://msorenss.github.io/mbl/apt/dists/stable/InRelease`.

## Local test

```bash
GPG_KEY_ID=<fingerprint> packaging/apt/build-apt-repo.sh ./debs ./site/apt
```

then point a sources line at `file:///…/site/apt` with `signed-by=` the written keyring.

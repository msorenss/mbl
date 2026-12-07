#!/usr/bin/env bash
# Build a signed APT repository (M5.12) from released .deb files.
#
#   build-apt-repo.sh <deb-dir> <out-dir>
#
# Layout written to <out-dir>:
#   pool/main/<package>_<version>_<arch>.deb
#   dists/stable/{Release,Release.gpg,InRelease}
#   dists/stable/main/binary-{amd64,arm64}/Packages{,.gz,.xz}
#   mbl-archive-keyring.gpg   (public key, binary, for signed-by=)
#   mbl.list                  (sources line, the same as packaging/apt/mbl.list)
#
# GPG_KEY_ID names the secret key that signs the repository (it must already be in the
# keyring). Without it the repository is written unsigned, which apt refuses: use that only
# for local tests. Needs apt-ftparchive (apt-utils), gpg and gpgv.
set -euo pipefail

DEB_DIR="${1:?usage: build-apt-repo.sh <deb-dir> <out-dir>}"
OUT_DIR="${2:?usage: build-apt-repo.sh <deb-dir> <out-dir>}"
GPG_KEY_ID="${GPG_KEY_ID:-}"
SUITE=stable
COMPONENT=main
ARCHES=(amd64 arm64)
HERE="$(cd "$(dirname "$0")" && pwd)"

shopt -s nullglob
debs=("${DEB_DIR}"/*.deb)
if [ "${#debs[@]}" -eq 0 ]; then
    echo "No .deb files in ${DEB_DIR}" >&2
    exit 1
fi

mkdir -p "${OUT_DIR}/pool/${COMPONENT}"
cp "${debs[@]}" "${OUT_DIR}/pool/${COMPONENT}/"

cd "${OUT_DIR}"
for arch in "${ARCHES[@]}"; do
    dir="dists/${SUITE}/${COMPONENT}/binary-${arch}"
    mkdir -p "${dir}"
    apt-ftparchive --arch "${arch}" packages "pool/${COMPONENT}" > "${dir}/Packages"
    gzip -9nc "${dir}/Packages" > "${dir}/Packages.gz"
    xz -9c "${dir}/Packages" > "${dir}/Packages.xz"
    if ! grep -q '^Package: mbl$' "${dir}/Packages"; then
        echo "No mbl package for ${arch}" >&2
        exit 1
    fi
done

apt-ftparchive \
    -o APT::FTPArchive::Release::Origin="MBL" \
    -o APT::FTPArchive::Release::Label="MBL" \
    -o APT::FTPArchive::Release::Suite="${SUITE}" \
    -o APT::FTPArchive::Release::Codename="${SUITE}" \
    -o APT::FTPArchive::Release::Architectures="${ARCHES[*]}" \
    -o APT::FTPArchive::Release::Components="${COMPONENT}" \
    -o APT::FTPArchive::Release::Description="MBL media server" \
    release "dists/${SUITE}" > "dists/${SUITE}/Release.tmp"
mv "dists/${SUITE}/Release.tmp" "dists/${SUITE}/Release"

cp "${HERE}/mbl.list" mbl.list

if [ -n "${GPG_KEY_ID}" ]; then
    gpg --batch --yes --local-user "${GPG_KEY_ID}" --armor --detach-sign \
        --output "dists/${SUITE}/Release.gpg" "dists/${SUITE}/Release"
    gpg --batch --yes --local-user "${GPG_KEY_ID}" --clearsign \
        --output "dists/${SUITE}/InRelease" "dists/${SUITE}/Release"
    gpg --batch --yes --export "${GPG_KEY_ID}" > mbl-archive-keyring.gpg
    # Check the signatures the way apt does, against the published key only.
    gpgv --keyring "$(pwd)/mbl-archive-keyring.gpg" "dists/${SUITE}/InRelease"
    gpgv --keyring "$(pwd)/mbl-archive-keyring.gpg" "dists/${SUITE}/Release.gpg" "dists/${SUITE}/Release"
else
    echo "GPG_KEY_ID is not set: the repository is unsigned (local tests only)" >&2
fi

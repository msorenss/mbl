#!/usr/bin/env bash
# Build a plugin to WASM and pack it as an MBL plugin package:
#   plugins/package.sh youtube-official   →   plugins/dist/<id>-<version>.zip
# Needs: rustup target add wasm32-unknown-unknown, and zip.
set -euo pipefail
dir="$(cd "$(dirname "$0")/$1" && pwd)"
cd "$dir"
cargo build --release --target wasm32-unknown-unknown
id=$(sed -n 's/^id = "\(.*\)"/\1/p' mbl-plugin.toml)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' mbl-plugin.toml)
entry=$(sed -n 's/^entry = "\(.*\)"/\1/p' mbl-plugin.toml)
crate=$(sed -n 's/^name = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr - _)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp mbl-plugin.toml "$stage/"
cp "target/wasm32-unknown-unknown/release/$crate.wasm" "$stage/$entry"
[ -f README.md ] && cp README.md "$stage/"
mkdir -p ../dist
out="$(cd .. && pwd)/dist/$id-$version.zip"
rm -f "$out"
(cd "$stage" && zip -q -X "$out" ./*)
sha256sum "$out"

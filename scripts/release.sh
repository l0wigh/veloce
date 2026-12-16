#!/bin/sh
# Builds and signs a release for `veloce update`. Publishes nothing:
# upload the two files of dist/ to the `[update].url` address.
# Usage: scripts/release.sh [minisign secret key]
set -eu
cd "$(dirname "$0")/.."
command -v minisign >/dev/null || { echo "minisign is not installed" >&2; exit 1; }
key=${1:-$HOME/.minisign/minisign.key}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target="linux-$(uname -m)"
cargo build --release
mkdir -p dist
cp target/release/veloce "dist/veloce-$target"
minisign -S -s "$key" -m "dist/veloce-$target" -t "veloce $version $target"

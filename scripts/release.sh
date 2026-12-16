#!/bin/sh
# Construit et signe une version pour `veloce update`. Ne publie rien :
# déposer les deux fichiers de dist/ à l'adresse `[update].url`.
# Usage : scripts/release.sh [clé secrète minisign]
set -eu
cd "$(dirname "$0")/.."
command -v minisign >/dev/null || { echo "minisign n'est pas installé" >&2; exit 1; }
key=${1:-$HOME/.minisign/minisign.key}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target="linux-$(uname -m)"
cargo build --release
mkdir -p dist
cp target/release/veloce "dist/veloce-$target"
minisign -S -s "$key" -m "dist/veloce-$target" -t "veloce $version $target"

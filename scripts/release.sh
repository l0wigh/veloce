#!/bin/sh
# Builds, signs and uploads a GitHub release: the binaries, their signatures and
# install.sh. The release is a draft unless --publish is given.
# Usage: scripts/release.sh [--publish | --no-upload] [--repo owner/name] [minisign secret key]
# The public key is read next to the secret key (.pub), or from VELOCE_UPDATE_PUBKEY.
set -eu
cd "$(dirname "$0")/.."

die() { echo "release: $*" >&2; exit 1; }

repo=${VELOCE_REPO:-L0Wigh/veloce}
key=$HOME/.minisign/minisign.key
upload=1
draft=--draft
while [ $# -gt 0 ]; do
    case $1 in
        --publish) draft= ;;
        --no-upload) upload= ;;
        --repo) [ $# -ge 2 ] || die "--repo needs a value"; repo=$2; shift ;;
        -*) die "unknown option $1" ;;
        *) key=$1 ;;
    esac
    shift
done

command -v minisign >/dev/null || die "minisign is not installed"
command -v bun >/dev/null || die "bun is not installed (https://bun.sh): it builds the web interface"
[ -z "$upload" ] || command -v gh >/dev/null || die "gh is not installed (or use --no-upload)"
pubkey=${VELOCE_UPDATE_PUBKEY:-$(sed -n 2p "${key%.key}.pub")}
[ -n "$pubkey" ] || die "no public key: set VELOCE_UPDATE_PUBKEY"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || die "no version in Cargo.toml"

# Compiled into the binary: where `veloce update` looks, and whom it trusts.
export VELOCE_UPDATE_URL="https://github.com/$repo/releases/latest/download"
export VELOCE_UPDATE_PUBKEY="$pubkey"

# The web interface is embedded in the binary. Built here, from scratch: without
# it, cargo would embed a placeholder page and the release would have no UI.
rm -rf apps/ui/dist
(cd apps/ui && bun install --frozen-lockfile && bun run build) ||
    die "the web interface did not build"
[ -f apps/ui/dist/index.html ] || die "the web interface did not build: no apps/ui/dist/index.html"

mkdir -p dist
rm -f dist/veloce-linux-* dist/install.sh

# add <arch> <built binary>: copies, signs and checks it against the public key.
add() {
    asset=dist/veloce-linux-$1
    cp "$2" "$asset"
    minisign -S -s "$key" -m "$asset" -t "veloce $version linux-$1"
    minisign -V -q -P "$pubkey" -m "$asset" || die "the public key does not match $key"
}
checksum() {
    if [ -f "dist/veloce-linux-$1" ]; then sha256sum "dist/veloce-linux-$1" | cut -d' ' -f1; fi
}

target_dir=${CARGO_TARGET_DIR:-target}
host=$(uname -m)
# Static (musl): the binary then runs whatever the glibc of the machine.
# Needs `rustup target add` and, on Debian, `apt install musl-tools`.
triple=$host-unknown-linux-musl
cargo build --release -p veloce --target "$triple"
add "$host" "$target_dir/$triple/release/veloce"
if [ "$host" = x86_64 ] && command -v cross >/dev/null; then
    triple=aarch64-unknown-linux-musl
    CROSS_BUILD_ENV_PASSTHROUGH="VELOCE_UPDATE_URL VELOCE_UPDATE_PUBKEY" \
        cross build --release -p veloce --target "$triple"
    add aarch64 "$target_dir/$triple/release/veloce"
else
    echo "release: building for $host only (aarch64 needs an x86_64 host with cross)" >&2
fi

sed -e "s|@VERSION@|$version|g" \
    -e "s|@REPO@|$repo|g" \
    -e "s|@PUBKEY@|$pubkey|g" \
    -e "s|@SHA256_X86_64@|$(checksum x86_64)|g" \
    -e "s|@SHA256_AARCH64@|$(checksum aarch64)|g" \
    scripts/install.sh.in >dist/install.sh
chmod 755 dist/install.sh

if [ -z "$upload" ]; then
    echo "release: veloce $version is in dist/, nothing uploaded"
    exit 0
fi
gh release create "v$version" dist/veloce-linux-* dist/install.sh \
    --repo "$repo" --title "veloce $version" --generate-notes ${draft:+"$draft"}

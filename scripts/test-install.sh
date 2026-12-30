#!/bin/sh
# Tests release.sh and the install.sh it renders against a fake release, with
# fake cargo, cross, minisign, gh, systemctl, claude and veloce, in a temporary
# HOME. Builds nothing, contacts nothing. Usage: scripts/test-install.sh
set -eu
repo_dir=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

fail() { echo "FAIL: $*" >&2; [ ! -f "$work/out" ] || cat "$work/out" >&2; exit 1; }
ok() { echo "ok: $*"; }

# Only these tools are on PATH: the real minisign, claude, etc. stay hidden.
mkdir -p "$work/tools" "$work/fake" "$work/signer" "$work/home" "$work/project/scripts"
for tool in sh curl sha256sum uname mktemp mkdir cp mv rm chmod cmp cat cut sed head grep dirname ls id; do
    ln -s "$(command -v "$tool")" "$work/tools/$tool"
done
script() { cat >"$1"; chmod 755 "$1"; }

script "$work/fake/veloce" <<'FAKE'
#!/bin/sh
echo "veloce $*" >>"$FAKE_LOG"
case $1 in
    --version) echo "veloce 0.1.0" ;;
    init)
        case " $* " in *" --help "*) echo "      --no-bots"; exit 0 ;; esac
        mkdir -p "$HOME/.veloce"
        [ -f "$HOME/.veloce/config.toml" ] || echo "# $*" >"$HOME/.veloce/config.toml" ;;
    open) [ -z "${FAKE_OPEN_FAILS:-}" ] || exit 1 ;;
    uninstall)
        rm -f "$0"
        case " $* " in *" --purge "*) rm -rf "$HOME/.veloce" ;; esac ;;
esac
FAKE
script "$work/signer/cargo" <<'FAKE'
#!/bin/sh
echo "cargo $* url=$VELOCE_UPDATE_URL key=$VELOCE_UPDATE_PUBKEY" >>"$FAKE_LOG"
mkdir -p "target/$(uname -m)-unknown-linux-musl/release"
cp "$FAKE_BINARY" "target/$(uname -m)-unknown-linux-musl/release/veloce"
FAKE
script "$work/signer/cross" <<'FAKE'
#!/bin/sh
echo "cross $*" >>"$FAKE_LOG"
mkdir -p target/aarch64-unknown-linux-musl/release
cp "$FAKE_BINARY" target/aarch64-unknown-linux-musl/release/veloce
FAKE
script "$work/signer/bun" <<'FAKE'
#!/bin/sh
echo "bun $*" >>"$FAKE_LOG"
case $1 in
    run)
        [ -z "${FAKE_BUN_FAILS:-}" ] || exit 1
        mkdir -p dist && echo ui >dist/index.html ;;
esac
FAKE
# A "signature" is the trusted comment, then the checksum of the file.
script "$work/signer/minisign" <<'FAKE'
#!/bin/sh
while [ $# -gt 0 ]; do
    case $1 in
        -S) mode=sign ;;
        -V) mode=verify ;;
        -Q) show=1 ;;
        -m) file=$2; shift ;;
        -t) comment=$2; shift ;;
        -x) signature=$2; shift ;;
        -s | -P) shift ;;
    esac
    shift
done
signature=${signature:-$file.minisig}
sum=$(sha256sum "$file" | cut -d' ' -f1)
if [ "$mode" = sign ]; then
    printf '%s\n%s\n' "$comment" "$sum" >"$signature"
else
    [ "$(sed -n 2p "$signature")" = "$sum" ] || exit 1
    [ -z "${show:-}" ] || sed -n 1p "$signature"
fi
FAKE
script "$work/signer/gh" <<'FAKE'
#!/bin/sh
echo "gh $*" >>"$FAKE_LOG"
FAKE
script "$work/fake/systemctl" <<'FAKE'
#!/bin/sh
echo "systemctl $*" >>"$FAKE_LOG"
FAKE

export FAKE_LOG="$work/log" FAKE_BINARY="$work/fake/veloce"
: >"$FAKE_LOG"
cp "$repo_dir/scripts/release.sh" "$repo_dir/scripts/install.sh.in" "$work/project/scripts/"
mkdir -p "$work/project/apps/ui"
printf '[workspace.package]\nversion = "0.1.0"\n' >"$work/project/Cargo.toml"
printf 'untrusted comment: fake\nRWfakeKey+/0\n' >"$work/key.pub"

release() {
    env -i HOME="$work/home" PATH="$work/signer:$work/tools" FAKE_LOG="$FAKE_LOG" FAKE_BINARY="$FAKE_BINARY" \
        FAKE_BUN_FAILS="${FAKE_BUN_FAILS:-}" sh "$work/project/scripts/release.sh" "$@" "$work/key.key" >"$work/out" 2>&1
}
dist=$work/project/dist

FAKE_BUN_FAILS=1
! release --no-upload || fail "release without a web interface"
grep -q 'web interface did not build' "$work/out" || fail "no build failure message"
FAKE_BUN_FAILS=
mv "$work/signer/bun" "$work/bun"
! release --no-upload || fail "release without bun"
grep -q 'bun is not installed' "$work/out" || fail "no bun message"
! grep -q '^cargo ' "$FAKE_LOG" || fail "cargo ran without a web interface"
mv "$work/bun" "$work/signer/bun"
: >"$FAKE_LOG"

release --no-upload || fail "release.sh --no-upload"
[ "$(grep -e '^bun ' -e '^cargo ' "$FAKE_LOG" | cut -d' ' -f1-3 | head -3)" = "bun install --frozen-lockfile
bun run build
cargo build --release" ] || fail "the web interface is not built before cargo"
! grep -q '^gh ' "$FAKE_LOG" || fail "--no-upload called gh"
grep -q 'url=https://github.com/L0Wigh/veloce/releases/latest/download key=RWfakeKey+/0' "$FAKE_LOG" ||
    fail "update source not given to the build"
arch=$(uname -m)
[ -f "$dist/veloce-linux-$arch" ] && [ -f "$dist/veloce-linux-$arch.minisig" ] || fail "assets"
! grep -q '@[A-Z0-9_]*@' "$dist/install.sh" || fail "placeholder left in install.sh"
grep -q "$(sha256sum "$dist/veloce-linux-$arch" | cut -d' ' -f1)" "$dist/install.sh" || fail "checksum not embedded"
sh -n "$dist/install.sh" || fail "sh -n"
if command -v dash >/dev/null; then dash -n "$dist/install.sh" || fail "dash -n"; fi
release || fail "release.sh"
grep -q '^gh release create v0.1.0 .*--draft' "$FAKE_LOG" || fail "not a draft by default"
: >"$FAKE_LOG"
release --publish --repo someone/fork || fail "release.sh --publish"
grep '^gh release create' "$FAKE_LOG" | grep -q -e '--repo someone/fork' || fail "--repo"
! grep -q -e '--draft' "$FAKE_LOG" || fail "--publish made a draft"
release --no-upload || fail "release.sh"
ok "release.sh"

cp "$dist/install.sh" "$work/install.sh"
cp -r "$dist" "$work/served"
bin=$work/home/.local/bin/veloce
data=$work/home/.veloce
path="$work/fake-path:$work/tools"
mkdir "$work/fake-path"
cp "$work/fake/systemctl" "$work/fake-path/"
rm "$work/fake/systemctl"
script "$work/fake-path/loginctl" <<'FAKE'
#!/bin/sh
echo "loginctl $*" >>"$FAKE_LOG"
[ -z "${FAKE_NO_LINGER:-}" ]
FAKE

# Piped, like `curl | sh`. Extra variables: `run VAR=value -- options`.
run() {
    vars=
    while [ "$1" != -- ]; do vars="$vars $1"; shift; done
    shift
    # shellcheck disable=SC2086
    env -i HOME="$work/home" PATH="$path" FAKE_LOG="$FAKE_LOG" VELOCE_BASE_URL="file://$work/served" $vars \
        sh -s -- "$@" <"$work/install.sh" >"$work/out" 2>&1
}
nothing_installed() {
    [ ! -e "$bin" ] && [ -z "$(ls -A "$work/home/.local/bin" 2>/dev/null)" ] || fail "$1 installed something"
}

echo tampered >>"$work/served/veloce-linux-$arch"
! run -- --yes || fail "tampered binary accepted"
grep -q 'checksum mismatch' "$work/out" || fail "no checksum message"
nothing_installed "a tampered binary"
cp "$dist/veloce-linux-$arch" "$work/served/"
ok "tampered binary refused"

! run -- --version 9.9.9 || fail "--version without minisign accepted"
grep -q 'needs minisign' "$work/out" || fail "no minisign message"
nothing_installed "--version"
ok "another version needs minisign"

lines=$(grep -c '' "$work/install.sh")
cp "$work/install.sh" "$work/full.sh"
cut_at=1
while [ "$cut_at" -lt "$lines" ]; do
    sed -n "1,${cut_at}p" "$work/full.sh" >"$work/install.sh"
    run -- || true
    nothing_installed "a script cut after line $cut_at of $lines"
    cut_at=$((cut_at + 1))
done
last=$(sed -n '$p' "$work/full.sh")
while [ ${#last} -gt 1 ]; do
    last=${last%?}
    { sed '$d' "$work/full.sh"; printf '%s' "$last"; } >"$work/install.sh"
    run -- || true
    nothing_installed "a script ending in '$last'"
done
cp "$work/full.sh" "$work/install.sh"
ok "truncated script does nothing"

: >"$FAKE_LOG"
run -- --provider claude-code --model some-model --service --yes || fail "install"
cmp -s "$bin" "$dist/veloce-linux-$arch" || fail "wrong binary"
grep -q 'is not in your PATH' "$work/out" || fail "no PATH warning"
grep -q 'code.claude.com/docs/en/setup' "$work/out" || fail "no claude instructions"
[ "$(grep -v -e '--version' -e '--help' "$FAKE_LOG")" = "veloce init --provider claude-code --model some-model --yes
veloce service install
loginctl enable-linger
systemctl --user try-restart veloce.service
veloce doctor" ] || fail "wrong calls: $(cat "$FAKE_LOG")"
# No screen: a phone or another computer is the way in.
grep -q 'web caddy --domain' "$work/out" && grep -q '2\. .*veloce pair$' "$work/out" ||
    fail "no next steps without a display"
shortcut=$work/home/.local/share/applications/veloce.desktop
[ ! -e "$shortcut" ] || fail "shortcut without a display"
ok "install"

: >"$FAKE_LOG"
run -- --service || fail "install for the web"
grep -q '^veloce init --no-bots --yes$' "$FAKE_LOG" || fail "bots made before the web assistant"
: >"$FAKE_LOG"
run -- || fail "install for the command line"
grep -q '^veloce init --yes$' "$FAKE_LOG" || fail "no example bots without the service"
! grep -q loginctl "$FAKE_LOG" || fail "linger without the service"
run FAKE_NO_LINGER=1 -- --service || fail "install without linger"
grep -q 'sudo loginctl enable-linger' "$work/out" || fail "no linger instructions"
: >"$FAKE_LOG"
run DISPLAY=:0 -- --service || fail "desktop install"
! grep -q '^veloce open' "$FAKE_LOG" || fail "browser opened again on a known install"
! grep -q loginctl "$FAKE_LOG" || fail "linger on a desktop"
rm "$work/home/.local/share/applications/veloce.desktop"
ok "web install: no example bots, linger"

run DISPLAY=:0 SSH_CONNECTION=x -- --service || fail "install over ssh"
grep -q 'veloce pair$' "$work/out" && [ ! -e "$shortcut" ] || fail "ssh taken for a desktop"
run DISPLAY=:0 -- --service || fail "install on a desktop"
grep -q 'veloce open$' "$work/out" || fail "no next step on a desktop"
grep -q "^Exec=\"$bin\" open\$" "$shortcut" || fail "no shortcut"
rm "$shortcut"
# The first time on a desktop: the browser opens, nothing is left to type.
rm -r "$data"
: >"$FAKE_LOG"
run DISPLAY=:0 -- --service || fail "first install on a desktop"
grep -q '^veloce open$' "$FAKE_LOG" || fail "browser not opened"
! grep -q 'next step' "$work/out" || fail "next step although the browser opened"
rm -r "$data" "$shortcut"
run DISPLAY=:0 FAKE_OPEN_FAILS=1 -- --service || fail "install when the browser does not open"
grep -q 'veloce open$' "$work/out" || fail "no next step when the browser does not open"
rm -r "$data" "$shortcut"
: >"$FAKE_LOG"
run -- --service || fail "first install on a server"
! grep -q '^veloce open' "$FAKE_LOG" || fail "browser opened on a server"
run WAYLAND_DISPLAY=w -- || fail "install without service"
! grep -q 'next step' "$work/out" && [ ! -e "$shortcut" ] || fail "web hints without the service"
ok "next step and desktop shortcut"

: >"$FAKE_LOG"
echo mine >"$data/config.toml"
printf '#!/bin/sh\n' >"$work/fake-path/claude"
chmod 755 "$work/fake-path/claude"
run VELOCE_PROVIDER=claude-code VELOCE_YES=1 -- || fail "re-run"
[ "$(cat "$data/config.toml")" = mine ] || fail "config rewritten"
! grep -q 'code.claude.com' "$work/out" || fail "claude not detected"
! grep -q -e 'service' -e 'systemctl' "$FAKE_LOG" || fail "unchanged binary restarted the service"
ok "re-run"

run VELOCE_PREFIX="$work/home/other" -- || fail "VELOCE_PREFIX"
[ -x "$work/home/other/veloce" ] || fail "VELOCE_PREFIX ignored"
ok "VELOCE_PREFIX"

cp "$work/signer/minisign" "$work/fake-path/"
run -- || fail "install with minisign"
grep -q 'signature verified' "$work/out" || fail "minisign not used"
! run -- --version 9.9.9 || fail "signature of another version accepted"
echo tampered >>"$work/served/veloce-linux-$arch"
! run -- || fail "bad signature accepted"
cmp -s "$bin" "$dist/veloce-linux-$arch" || fail "installed despite a bad signature"
rm "$work/fake-path/minisign"
cp "$dist/veloce-linux-$arch" "$work/served/"
ok "minisign path (fake minisign)"

: >"$FAKE_LOG"
! run -- --uninstall --purge || fail "--purge without --yes accepted when piped"
[ -x "$bin" ] && [ -d "$data" ] || fail "removed without --yes"
run -- --uninstall || fail "uninstall"
[ ! -e "$bin" ] && [ -d "$data" ] || fail "uninstall must remove the binary and keep the data"
run -- --uninstall || fail "second uninstall"
run -- --yes || fail "install again"
run VELOCE_UNINSTALL=1 -- --purge --yes || fail "purge"
[ ! -e "$bin" ] && [ ! -e "$data" ] || fail "purge left files"
grep -q '^veloce uninstall --purge --yes$' "$FAKE_LOG" || fail "uninstall call"
ok "uninstall and purge"
echo "all install tests passed"

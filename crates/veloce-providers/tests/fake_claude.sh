#!/bin/sh
# Fake `claude`, run through a symlink: records what it receives next to the
# link, then plays the `out` file found there.
dir=$(dirname "$0")
echo $$ > "$dir/pid"
printf '%s\n' "$@" > "$dir/args"
env > "$dir/env"
pwd > "$dir/pwd"
previous=
for argument; do
    [ "$previous" = --system-prompt-file ] && cp "$argument" "$dir/system"
    previous=$argument
done
cat > "$dir/stdin"
cat "$dir/out"
[ -f "$dir/hang" ] && exec sleep 60
[ -f "$dir/fail" ] && { echo "something broke" >&2; exit 3; }
exit 0

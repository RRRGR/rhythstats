#!/usr/bin/env bash
# Run under xvfb-run with the packaged executable and an empty profile.
set -euo pipefail
stage=$(mktemp -d)
trap 'kill "${app:-}" "${wm:-}" 2>/dev/null || true; rm -rf "$stage"' EXIT
tar -xzf dist/RhythStats-*-linux-x86_64.tar.gz -C "$stage"
export RHYTHSTATS_DATA_DIR="$stage/settings" XDG_RUNTIME_DIR="$stage"
mkdir "$RHYTHSTATS_DATA_DIR"
echo '{}' > "$RHYTHSTATS_DATA_DIR/config.json"
openbox &
wm=$!
sleep 1
"$stage/RhythStats/rhythstats" &
app=$!
for _ in {1..45}; do
    sleep 1
    kill -0 "$app"
    [[ -s "$RHYTHSTATS_DATA_DIR/records.sqlite3" ]] || continue
    window=$(xdotool search --onlyvisible --name '^RhythStats$' 2>/dev/null | head -1) || continue
    # A mapped window may still be blank if Vulkan presentation failed.
    colors=$(import -window "$window" -resize 200 -format '%k' info:) || continue
    if (( colors > 16 )); then
        echo "RhythStats initialized and rendered its dashboard"
        exit 0
    fi
done
echo "No rendered RhythStats window after 45 seconds" >&2
exit 1

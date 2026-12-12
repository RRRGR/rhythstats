#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
test -n "$version"
if [[ -n "${RELEASE_TAG:-}" && "$RELEASE_TAG" != "v$version" ]]; then
    echo "Tag $RELEASE_TAG does not match v$version" >&2
    exit 1
fi
target=$(rustc -vV | awk '/^host:/ {print $2}')
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p dist "$stage/check" "$stage/settings"
case "$target" in
    aarch64-apple-darwin|x86_64-apple-darwin)
        app="$stage/RhythStats.app"
        resources="$app/Contents/Resources"
        binary=RhythStats.app/Contents/MacOS/rhythstats
        mkdir -p "$app/Contents/MacOS"
        cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>io.github.rhythstats</string>
<key>CFBundleName</key><string>RhythStats</string>
<key>CFBundleExecutable</key><string>rhythstats</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppleEventsUsageDescription</key><string>Identify the foreground game window for local result recognition.</string>
</dict></plist>
PLIST
        plutil -lint "$app/Contents/Info.plist"
        ;;
    x86_64-unknown-linux-gnu)
        resources="$stage/RhythStats"
        binary=RhythStats/rhythstats
        ;;
    *) echo "Unsupported target $target" >&2; exit 1 ;;
esac
mkdir -p "$resources/data/sdvx" "$resources/data/oraja"
install -m 755 target/release/rhythstats "$stage/$binary"
cp README.md README.ja.md LICENSE THIRD_PARTY_NOTICES.md "$resources/"
cp data/{oraja,sdvx}-stream.example.json "$resources/data/"
cp data/sdvx/{README.md,LICENSE} "$resources/data/sdvx/"
cp data/oraja/WALKURE-LICENSE "$resources/data/oraja/"
pwsh -NoProfile -File scripts/generate-dependency-notices.ps1 -Target "$target" -OutputDirectory "$resources/dependency-notices"
test -s "$resources/dependency-notices/INDEX.md"

if [[ "$target" == *-apple-darwin ]]; then
    codesign --force --sign - "$app"
    archive="dist/RhythStats-v$version-macOS-${target%%-*}.app.zip"
    ditto -c -k --keepParent "$app" "$archive"
    ditto -x -k "$archive" "$stage/check"
    codesign --verify --strict "$stage/check/RhythStats.app"
else
    archive="dist/RhythStats-v$version-linux-x86_64.tar.gz"
    tar -czf "$archive" -C "$stage" RhythStats
    tar -xzf "$archive" -C "$stage/check"
fi
echo '{}' > "$stage/settings/config.json"
RHYTHSTATS_DATA_DIR="$stage/settings" "$stage/check/$binary" --check-imports

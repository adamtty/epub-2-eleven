#!/usr/bin/env bash
# Redraws app/macos/icon.icns from app/macos/icon.swift (needs the Xcode command line tools).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
swiftc -O -o "$work/icon" "$root/app/macos/icon.swift"
"$work/icon" "$work/icon-1024.png"
mkdir "$work/icon.iconset"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" "$work/icon-1024.png" --out "$work/icon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$work/icon-1024.png" --out "$work/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$work/icon.iconset" -o "$root/app/macos/icon.icns"
echo "$root/app/macos/icon.icns"

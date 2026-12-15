#!/usr/bin/env bash
# Builds the app bundle, target/release/bundle/macos/epub-2-eleven.app: the app, the icon and Info.plist from
# app/macos, and the licenses of everything in it in Contents/Resources, signed with the hardened runtime.
#
# Paths are remapped so the binary doesn't record where it was built: the checkout becomes /build and the cargo home
# (where crate sources live) becomes /cargo. Without this, panic messages embed paths like /Users/<name>/.cargo/...
#
# APPLE_SIGNING_IDENTITY picks the signature: "-" (the default) signs ad hoc; anything else names a Developer ID
# identity in the keychain. Extra arguments go to `cargo build`.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
identity=${APPLE_SIGNING_IDENTITY:--}
triple=aarch64-apple-darwin

cargo_home=${CARGO_HOME:-$HOME/.cargo}
mkdir -p "$cargo_home" # so the path below resolves on a first build too
flags=("--remap-path-prefix=$cargo_home=/cargo")
# also the path with symlinks resolved, in case that's the one cargo passes to rustc. Never an empty prefix: it would
# match every path, and as the later flag it would win.
real_home=$(cd "$cargo_home" && pwd -P)
if [ -n "$real_home" ] && [ "$real_home" != "$cargo_home" ]; then flags+=("--remap-path-prefix=$real_home=/cargo"); fi
flags+=("--remap-path-prefix=$root=/build")
# the encoded form (separated by 0x1f) so a path with spaces stays one argument
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; printf '%s' "${flags[*]}")
export CARGO_ENCODED_RUSTFLAGS
unset RUSTFLAGS
# the oldest macOS the app runs on, matching Info.plist's LSMinimumSystemVersion
export MACOSX_DEPLOYMENT_TARGET=11.0

cd "$root"
cargo build --release --locked --target "$triple" -p epub-2-eleven "$@"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
app="$root/target/release/bundle/macos/epub-2-eleven.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
sed "s/__VERSION__/$version/g" app/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
cp app/macos/icon.icns "$app/Contents/Resources/icon.icns"
cp LICENSE THIRD_PARTY_NOTICES.md "$app/Contents/Resources/"
python3 -I scripts/third-party-licenses.py "$app/Contents/Resources/THIRD_PARTY_LICENSES.txt"
cp "target/$triple/release/epub-2-eleven" "$app/Contents/MacOS/epub-2-eleven"
chmod 755 "$app/Contents/MacOS/epub-2-eleven"

# A Developer ID signature carries a secure timestamp, which notarisation requires; an ad-hoc one can't.
sign=(codesign --force --options runtime --sign "$identity")
if [ "$identity" = - ]; then sign+=(--timestamp=none); else sign+=(--timestamp); fi
"${sign[@]}" "$app"
codesign --verify --deep --strict "$app"
echo "$app (version $version, signed: $identity)"

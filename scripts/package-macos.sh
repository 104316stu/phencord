#!/bin/sh
# Builds a self-contained macOS `Phencord Installer.app` bundle and `PhencordInstaller-macos-universal.dmg`.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIST="$ROOT/dist"
APP="$DIST/Phencord Installer.app"
DMG="$DIST/PhencordInstaller-macos-universal.dmg"

VERSION="$(awk -F'"' '/^\[workspace\.package\]/{in_pkg=1; next} /^\[/{in_pkg=0} in_pkg && /^version[[:space:]]*=/{print $2; exit}' "$ROOT/Cargo.toml")"
if [ -z "$VERSION" ]; then
  echo "Failed to read workspace version from $ROOT/Cargo.toml" >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT"

echo "Building release binaries (v$VERSION)..."
unset PHENCORD_EMBED_WASM_BUNDLE_PATH PHENCORD_EMBED_WASM_MANIFEST_PATH
cargo build --release -p phencord-launcher -p phencord-loader -p phencord-installer

rm -rf "$APP" "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$ROOT/target/release/phencord-installer" "$APP/Contents/MacOS/phencord-installer"
cp "$ROOT/target/release/phencord"           "$APP/Contents/MacOS/phencord"
cp "$ROOT/target/release/libphencord.dylib"  "$APP/Contents/MacOS/libphencord.dylib"
cp "$ROOT/assets/Phencord.icns"              "$APP/Contents/Resources/Phencord.icns"
chmod +x "$APP/Contents/MacOS/phencord-installer" "$APP/Contents/MacOS/phencord" "$APP/Contents/MacOS/libphencord.dylib"

EXPLICIT_WASM_DIR="${PHENCORD_WASM_DIR:-}"
WASM_DIR="$EXPLICIT_WASM_DIR"
if [ -z "$WASM_DIR" ]; then
  if [ -d "$ROOT/dist/wasm-in" ]; then
    WASM_DIR="$ROOT/dist/wasm-in"
  elif [ -d "$ROOT/target/wasm-plugins" ]; then
    WASM_DIR="$ROOT/target/wasm-plugins"
  fi
fi

if [ -n "$WASM_DIR" ] && [ -f "$WASM_DIR/phencord-plugins-wasm.tar.gz" ] && [ -f "$WASM_DIR/plugins-manifest.json" ]; then
  cp "$WASM_DIR/phencord-plugins-wasm.tar.gz" "$APP/Contents/Resources/phencord-plugins-wasm.tar.gz"
  cp "$WASM_DIR/plugins-manifest.json"        "$APP/Contents/Resources/plugins-manifest.json"
  chmod 0644 "$APP/Contents/Resources/phencord-plugins-wasm.tar.gz" "$APP/Contents/Resources/plugins-manifest.json"
elif [ -n "$WASM_DIR" ] && [ -f "$WASM_DIR/plugins-manifest.json" ] && [ -n "$(find "$WASM_DIR" -maxdepth 1 -type f -name '*.wasm' -print -quit)" ]; then
  WASM_LIST="$(mktemp)"
  trap 'rm -f "$WASM_LIST"' EXIT
  {
    printf '%s\n' "plugins-manifest.json"
    (cd "$WASM_DIR" && find . -maxdepth 1 -type f -name '*.wasm' -exec basename -- {} \; | LC_ALL=C sort)
  } > "$WASM_LIST"
  COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs -cf - -C "$WASM_DIR" -T "$WASM_LIST" \
    | gzip -n > "$APP/Contents/Resources/phencord-plugins-wasm.tar.gz"
  cp "$WASM_DIR/plugins-manifest.json" "$APP/Contents/Resources/plugins-manifest.json"
  chmod 0644 "$APP/Contents/Resources/phencord-plugins-wasm.tar.gz" "$APP/Contents/Resources/plugins-manifest.json"
elif [ -n "$EXPLICIT_WASM_DIR" ]; then
  echo "PHENCORD_WASM_DIR='$EXPLICIT_WASM_DIR' is missing phencord-plugins-wasm.tar.gz and plugins-manifest.json" >&2
  exit 1
else
  echo "Note: no WASM plugin bundle found; packaging without built-in WASM plugins." >&2
fi

cat <<EOF > "$APP/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Phencord Installer</string>
    <key>CFBundleExecutable</key>
    <string>phencord-installer</string>
    <key>CFBundleIconFile</key>
    <string>Phencord</string>
    <key>CFBundleIdentifier</key>
    <string>dev.phencord.installer</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Phencord Installer</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

# Build styled drag-to-Applications DMG (Retina background, custom volume icon, Finder icon layout)
"$ROOT/scripts/create-dmg.sh" "$APP" "$DMG" "Phencord Installer"

echo "Packaged:"
echo "  App: $APP"
echo "  DMG: $DMG"

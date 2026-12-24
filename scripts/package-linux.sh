#!/bin/sh
# Builds a self-contained Linux `PhencordInstaller-linux-<arch>` binary (with bundled
# libphencord.so + phencord) plus `phencord-linux-<arch>.tar.gz`.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIST="$ROOT/dist"
TARGET="${1:-}"
EXPLICIT_WASM_DIR="${2:-${PHENCORD_WASM_DIR:-}}"
WASM_DIR="$EXPLICIT_WASM_DIR"
if [ -z "$WASM_DIR" ]; then
  if [ -d "$ROOT/dist/wasm-in" ]; then
    WASM_DIR="$ROOT/dist/wasm-in"
  elif [ -d "$ROOT/target/wasm-plugins" ]; then
    WASM_DIR="$ROOT/target/wasm-plugins"
  fi
fi

WASM_BUNDLE=""
WASM_MANIFEST=""
if [ -n "$WASM_DIR" ] && [ -f "$WASM_DIR/phencord-plugins-wasm.tar.gz" ] && [ -f "$WASM_DIR/plugins-manifest.json" ]; then
  WASM_DIR_ABS="$(cd "$WASM_DIR" && pwd)"
  WASM_BUNDLE="$WASM_DIR_ABS/phencord-plugins-wasm.tar.gz"
  WASM_MANIFEST="$WASM_DIR_ABS/plugins-manifest.json"
elif [ -n "$EXPLICIT_WASM_DIR" ]; then
  echo "WASM dir '$EXPLICIT_WASM_DIR' is missing phencord-plugins-wasm.tar.gz and plugins-manifest.json" >&2
  exit 1
else
  echo "Note: no WASM plugin bundle found; packaging without built-in WASM plugins." >&2
fi

VERSION="$(awk -F'"' '/^\[workspace\.package\]/{in_pkg=1; next} /^\[/{in_pkg=0} in_pkg && /^version[[:space:]]*=/{print $2; exit}' "$ROOT/Cargo.toml")"
if [ -z "$VERSION" ]; then
  echo "Failed to read workspace version from $ROOT/Cargo.toml" >&2
  exit 1
fi

TARGET_ROOT="${CARGO_TARGET_DIR:-$ROOT/target}"
if [ -n "$TARGET" ]; then
  case "$TARGET" in
    aarch64*) ARCH="aarch64" ;;
    *) ARCH="x86_64" ;;
  esac
  TARGET_DIR="$TARGET_ROOT/$TARGET/release"
else
  case "$(uname -m)" in
    aarch64|arm64) ARCH="aarch64" ;;
    *) ARCH="x86_64" ;;
  esac
  TARGET_DIR="$TARGET_ROOT/release"
fi

mkdir -p "$DIST"
cd "$ROOT"

echo "Building Phencord loader & launcher v$VERSION (linux-$ARCH)..."
if [ -n "$TARGET" ]; then
  cargo build --release --target "$TARGET" -p phencord-loader -p phencord-launcher
else
  cargo build --release -p phencord-loader -p phencord-launcher
fi

LOADER_SO="$TARGET_DIR/libphencord.so"
LAUNCHER_BIN="$TARGET_DIR/phencord"

echo "Building self-contained PhencordInstaller-linux-$ARCH..."
if [ -n "$WASM_BUNDLE" ]; then
  if [ -n "$TARGET" ]; then
    PHENCORD_EMBED_LOADER_PATH="$LOADER_SO" \
    PHENCORD_EMBED_LAUNCHER_PATH="$LAUNCHER_BIN" \
    PHENCORD_EMBED_WASM_BUNDLE_PATH="$WASM_BUNDLE" \
    PHENCORD_EMBED_WASM_MANIFEST_PATH="$WASM_MANIFEST" \
      cargo build --release --target "$TARGET" -p phencord-installer
  else
    PHENCORD_EMBED_LOADER_PATH="$LOADER_SO" \
    PHENCORD_EMBED_LAUNCHER_PATH="$LAUNCHER_BIN" \
    PHENCORD_EMBED_WASM_BUNDLE_PATH="$WASM_BUNDLE" \
    PHENCORD_EMBED_WASM_MANIFEST_PATH="$WASM_MANIFEST" \
      cargo build --release -p phencord-installer
  fi
elif [ -n "$TARGET" ]; then
  unset PHENCORD_EMBED_WASM_BUNDLE_PATH PHENCORD_EMBED_WASM_MANIFEST_PATH
  PHENCORD_EMBED_LOADER_PATH="$LOADER_SO" \
  PHENCORD_EMBED_LAUNCHER_PATH="$LAUNCHER_BIN" \
    cargo build --release --target "$TARGET" -p phencord-installer
else
  unset PHENCORD_EMBED_WASM_BUNDLE_PATH PHENCORD_EMBED_WASM_MANIFEST_PATH
  PHENCORD_EMBED_LOADER_PATH="$LOADER_SO" \
  PHENCORD_EMBED_LAUNCHER_PATH="$LAUNCHER_BIN" \
    cargo build --release -p phencord-installer
fi

STANDALONE_OUT="$DIST/PhencordInstaller-linux-$ARCH"
TAR_OUT="$DIST/phencord-linux-$ARCH.tar.gz"

cp "$TARGET_DIR/phencord-installer" "$STANDALONE_OUT"
chmod +x "$STANDALONE_OUT"

if [ -n "$WASM_BUNDLE" ]; then
  STAGE="$(mktemp -d)"
  trap 'rm -rf "$STAGE"' EXIT
  cp "$TARGET_DIR/phencord-installer" "$TARGET_DIR/phencord" "$TARGET_DIR/libphencord.so" "$STAGE/"
  cp "$WASM_BUNDLE" "$STAGE/phencord-plugins-wasm.tar.gz"
  cp "$WASM_MANIFEST" "$STAGE/plugins-manifest.json"
  chmod 0644 "$STAGE/phencord-plugins-wasm.tar.gz" "$STAGE/plugins-manifest.json"
  tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
    -cf - -C "$STAGE" phencord-installer phencord libphencord.so phencord-plugins-wasm.tar.gz plugins-manifest.json \
    | gzip -n > "$TAR_OUT"
else
  tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
    -cf - -C "$TARGET_DIR" phencord-installer phencord libphencord.so \
    | gzip -n > "$TAR_OUT"
fi

echo "Packaged:"
echo "  Standalone: $STANDALONE_OUT"
echo "  Archive:    $TAR_OUT"

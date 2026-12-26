#!/bin/sh
# Phencord cross-platform installer for macOS (arm64 + Intel x86_64) and Linux (x86_64 + arm64).
set -eu

REPO="${PHENCORD_REPO:-aerosstube/phencord}"
case "$REPO" in
  ""|*/*/*|/*|*/|*[!A-Za-z0-9._/-]*)
    echo "Invalid PHENCORD_REPO: $REPO" >&2
    exit 1
    ;;
  */*)
    REPO_OWNER="${REPO%%/*}"
    REPO_NAME="${REPO#*/}"
    case "$REPO_OWNER" in ""|.|..) echo "Invalid PHENCORD_REPO: $REPO" >&2; exit 1 ;; esac
    case "$REPO_NAME" in ""|.|..) echo "Invalid PHENCORD_REPO: $REPO" >&2; exit 1 ;; esac
    ;;
  *)
    echo "Invalid PHENCORD_REPO: $REPO" >&2
    exit 1
    ;;
esac

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin) ASSET="Phencord-macos-universal.tar.gz" ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64) ASSET="phencord-linux-x86_64.tar.gz" ;;
      aarch64|arm64) ASSET="phencord-linux-aarch64.tar.gz" ;;
      *) echo "Unsupported Linux arch: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *) echo "Unsupported OS: $OS (use install.ps1 on Windows)" >&2; exit 1 ;;
esac

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fetch_release_tags() {
  curl --proto '=https' --tlsv1.2 -fsSL -H 'Accept: application/vnd.github+json' \
    "https://api.github.com/repos/$REPO/releases?per_page=30" 2>/dev/null | \
    grep -oE '"tag_name"[[:space:]]*:[[:space:]]*"[^"]+"' | \
    sed -E 's/.*"([^"]+)"$/\1/' || true
}

find_beta_tag() {
  fetch_release_tags | \
    grep -E '^v[0-9]+\.[0-9]+\.[0-9]+' | \
    grep -Ev -- '-nightly(\.|$)' | \
    head -n 1 || true
}

find_nightly_tag() {
  TAGS="$(fetch_release_tags)"
  VER_TAG="$(printf '%s\n' "$TAGS" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+-nightly(\.|$)' | head -n 1 || true)"
  if [ -n "$VER_TAG" ]; then
    printf '%s\n' "$VER_TAG"
  elif printf '%s\n' "$TAGS" | grep -Fxq 'nightly'; then
    printf '%s\n' "nightly"
  fi
}

REQUESTED_CHANNEL="${PHENCORD_CHANNEL:-}"
CHANNEL="${REQUESTED_CHANNEL:-beta}"
SUMS_DOWNLOADED=0

case "$CHANNEL" in
  beta|stable)
    CHANNEL="beta"
    BASE="https://github.com/$REPO/releases/latest/download"
    if curl --proto '=https' --tlsv1.2 -fsSL "$BASE/checksums.sha256" -o "$TMP/checksums.sha256" 2>/dev/null; then
      SUMS_DOWNLOADED=1
    else
      BETA_TAG="$(find_beta_tag)"
      if [ -n "$BETA_TAG" ]; then
        CHANNEL="beta ($BETA_TAG)"
        BASE="https://github.com/$REPO/releases/download/$BETA_TAG"
      elif [ -z "$REQUESTED_CHANNEL" ]; then
        NIGHTLY_TAG="$(find_nightly_tag)"
        if [ -z "$NIGHTLY_TAG" ]; then
          echo "No published release found in $REPO" >&2
          exit 1
        fi
        CHANNEL="nightly ($NIGHTLY_TAG)"
        BASE="https://github.com/$REPO/releases/download/$NIGHTLY_TAG"
        echo "No beta release published yet; falling back to $CHANNEL..."
      else
        echo "No published beta release found in $REPO" >&2
        exit 1
      fi
    fi
    ;;
  nightly)
    TAG="$(find_nightly_tag)"
    if [ -z "$TAG" ]; then
      echo "No published nightly release found in $REPO" >&2
      exit 1
    fi
    CHANNEL="nightly ($TAG)"
    BASE="https://github.com/$REPO/releases/download/$TAG"
    ;;
  *)
    echo "Invalid PHENCORD_CHANNEL: $CHANNEL (expected beta or nightly)" >&2
    exit 1
    ;;
esac

echo "Downloading $ASSET ($CHANNEL) and checksums.sha256..."
if [ "$SUMS_DOWNLOADED" -eq 0 ]; then
  curl --proto '=https' --tlsv1.2 -fsSL "$BASE/checksums.sha256" -o "$TMP/checksums.sha256"
fi
curl --proto '=https' --tlsv1.2 -fsSL "$BASE/$ASSET" -o "$TMP/$ASSET"

EXPECTED="$(awk -v asset="$ASSET" '{
  name = $2
  sub(/^\*/, "", name)
  if (NF == 2 && name == asset && length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/) {
    print tolower($1)
    exit
  }
}' "$TMP/checksums.sha256")"
if [ -z "$EXPECTED" ]; then
  echo "Checksum for $ASSET not found in checksums.sha256" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$TMP/$ASSET" | awk '{print tolower($1)}')"
else
  ACTUAL="$(shasum -a 256 "$TMP/$ASSET" | awk '{print tolower($1)}')"
fi

if [ "$EXPECTED" != "$ACTUAL" ]; then
  echo "SHA-256 mismatch! Expected $EXPECTED, got $ACTUAL" >&2
  exit 1
fi

EXTRACT="$TMP/extract"
mkdir -p "$EXTRACT"
tar -xzf "$TMP/$ASSET" -C "$EXTRACT"

if [ "$OS" = "Darwin" ]; then
  APP_DIR="/Applications"
  [ -w "$APP_DIR" ] || APP_DIR="$HOME/Applications"
  mkdir -p "$APP_DIR"

  if [ -d "$EXTRACT/Phencord Installer.app" ]; then
    DEST="$APP_DIR/Phencord Installer.app"
    rm -rf "$DEST"
    mv "$EXTRACT/Phencord Installer.app" "$DEST"
    xattr -cr "$DEST" 2>/dev/null || true
    echo "Installed $DEST"
    if [ "${PHENCORD_NO_OPEN:-0}" != "1" ]; then
      echo "Opening Phencord Installer..."
      open "$DEST" || true
    fi
  elif [ -d "$EXTRACT/Phencord.app" ]; then
    DEST="$APP_DIR/Phencord.app"
    rm -rf "$DEST"
    mv "$EXTRACT/Phencord.app" "$DEST"
    xattr -cr "$DEST" 2>/dev/null || true
    echo "Installed $DEST"
  else
    echo "Extracted archive does not contain Phencord Installer.app" >&2
    exit 1
  fi
else
  if [ ! -f "$EXTRACT/phencord" ] || [ ! -f "$EXTRACT/libphencord.so" ]; then
    echo "Extracted archive is missing phencord or libphencord.so" >&2
    exit 1
  fi
  DEST="$HOME/.local/opt/phencord"
  mkdir -p "$DEST"
  cp "$EXTRACT/phencord" "$EXTRACT/libphencord.so" "$DEST/"
  chmod +x "$DEST/phencord"
  if [ -f "$EXTRACT/phencord-plugins-wasm.tar.gz" ] || [ -f "$EXTRACT/plugins-manifest.json" ]; then
    if [ ! -f "$EXTRACT/phencord-plugins-wasm.tar.gz" ] || [ ! -f "$EXTRACT/plugins-manifest.json" ]; then
      echo "Extracted archive must include both phencord-plugins-wasm.tar.gz and plugins-manifest.json" >&2
      exit 1
    fi
    cp "$EXTRACT/phencord-plugins-wasm.tar.gz" "$EXTRACT/plugins-manifest.json" "$DEST/"
    chmod 0644 "$DEST/phencord-plugins-wasm.tar.gz" "$DEST/plugins-manifest.json"
  else
    rm -f "$DEST/phencord-plugins-wasm.tar.gz" "$DEST/plugins-manifest.json"
  fi
  "$DEST/phencord" init
  echo "Copied Phencord to $DEST"

  INSTALLER="$DEST/phencord-installer"
  rm -f "$INSTALLER"
  if [ -f "$EXTRACT/phencord-installer" ]; then
    mv "$EXTRACT/phencord-installer" "$INSTALLER"
    chmod +x "$INSTALLER"
  fi
  # Without a desktop, a library or a graphics driver the window ends at once. Then commands do the same work.
  WINDOW=""
  if [ "${PHENCORD_NO_OPEN:-0}" != "1" ] && [ -x "$INSTALLER" ] && [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    echo "Opening Phencord Installer. Click its button to go on."
    nohup "$INSTALLER" >/dev/null 2>&1 &
    WINDOW=$!
    sleep 3
    kill -0 "$WINDOW" 2>/dev/null || wait "$WINDOW" || WINDOW=""
    [ -n "$WINDOW" ] || echo "The window cannot be shown on this computer."
  fi
  if [ -z "$WINDOW" ]; then
    echo "To finish, run these three commands. They download Discord Phoenix, put Phencord into it and start it."
    echo "  \"$DEST/phencord\" download-phoenix"
    echo "  \"$DEST/phencord\" install"
    echo "  \"$DEST/phencord\" run"
  fi
fi

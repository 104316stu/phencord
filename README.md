<p align="center">
  <img src="assets/phencord-128.png" width="112" height="112" alt="Phencord Logo" />
</p>

<h1 align="center">Phencord</h1>

<p align="center">
  <strong>The native Rust mod for Discord Phoenix.</strong><br />
  A full native <strong>Vencord equivalent</strong> and <strong>BetterDiscord replacement</strong> built from scratch for Discord's new GPUI desktop client (<code>Discord Development</code> / Discord Phoenix).
</p>

<p align="center">
  <img src="https://img.shields.io/badge/built%20with-Rust-dea584?style=for-the-badge&logo=rust" alt="Built with Rust" />
  <img src="https://img.shields.io/badge/plugins-180%20built--in-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="180 Built-in Plugins" />
  <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-2b2d31?style=for-the-badge" alt="Cross-platform" />
  <img src="https://img.shields.io/badge/license-MIT-43b581?style=for-the-badge" alt="MIT License" />
</p>

---

## Why Phencord?

Classic Discord client mods like **Vencord**, **BetterDiscord**, **Equicord**, and **Vesktop** rely on Electron, Chromium DevTools, Webpack module patching, and DOM CSS injection.

**Discord Phoenix** (Discord's next-generation native desktop rewrite powered by Rust and **GPUI**) removes Electron and Chromium completely — meaning traditional Electron-based mods cannot load into it.

**Phencord** brings the complete **Vencord & BetterDiscord experience natively to Discord Phoenix** with zero Electron bloat:

- **100% Native Rust Injection** — dynamic signature scanning (`Mach-O`, `PE`, `ELF`) and atomic ARM64 / x86_64 inline hooks directly in memory.
- **1-to-1 Vencord Settings UI** — native `Phencord`, `Plugins`, `Themes`, `Updater`, `Backup & Restore`, and `Cloud` tabs rendered directly inside Discord Phoenix's GPUI settings tree using Discord's own native widgets.
- **180 Built-in Vencord Plugins, Ported Natively to Rust** — including `FakeNitro`, `ClearURLs`, `MessageLogger`, `TextReplace`, `CustomCommands`, `VoiceMessages`, `AlwaysAnimate`, `SpotifyCrack`, `AnonymiseFileNames`, and 170+ more.
- **Strictly Lazy Zero-Overhead Runtime** — disabled plugins attach **0 hooks** and do **0 background work**; Phencord keeps Discord Phoenix's tiny native memory footprint intact.
- **BetterDiscord & Vencord `.theme.css` Themes + QuickCSS** — parses standard `.theme.css` variables and patches Discord Phoenix's live `ManaTheme` semantic color table with automatic hot-reload.
- **Event-Driven Metal Wallpaper Backdrop (macOS)** — custom PNG/JPEG/WebP wallpapers with blur, dim, surface opacity, and fit controls at **~0% idle CPU & GPU**.
- **Built-in Official Discord Phoenix Downloader & Access Gate Bypass** — install official Discord Phoenix straight from the GUI installer and unlock desktop Phoenix access in memory without touching Discord's server logic.
- **Cross-Platform Native GUI Installer** — styled Vencord-like installer for **macOS** (Universal `arm64` + Intel `x86_64` styled DMG), **Windows** (standalone single-file `.exe` for `x86_64` + `arm64`), and **Linux** (`x86_64` + `arm64`).
- **Release Channels (`Beta` / `Nightly`)** — switch update channels directly inside Discord Settings (`Phencord > Updater`), with Vencord-style bottom-right update toast notifications.
- **Sandboxed QuickJS User Plugins** — optional custom user scripts with execution-time interrupts, stack caps, and directory-bound enablement.

---

## Comparison: Phencord vs Vencord / BetterDiscord

| Feature | Vencord / BetterDiscord | **Phencord** |
|---|---|---|
| Target Discord Client | Classic Electron / Chromium Discord | **Discord Phoenix** (Native GPUI / `Discord Development`) |
| Works on Discord Phoenix? | No (Electron / Webpack only) | **Yes — built natively for Discord Phoenix** |
| Runtime Language | JavaScript / TypeScript | **Native Rust** (+ optional sandboxed QuickJS) |
| Built-in Plugins | Vencord Plugin Suite | **180 Vencord plugins ported natively to Rust** (lazy-loaded) |
| `.theme.css` & QuickCSS | DOM CSS injection | **Native `ManaTheme` live semantic patching + hot-reload** |
| Custom Wallpaper Background | CSS background | **Zero-idle GPU Metal backdrop** (macOS) |
| Settings UI | React inside Discord Settings | **Native GPUI widgets inside Discord Phoenix Settings** |
| Installer | VencordInstaller | **Phencord Installer** (macOS DMG, Windows standalone `.exe`, Linux binary) |
| Update Channels | Stable / Dev | **`Beta` (`v0.x.y`) and rolling `Nightly`** |

---

## Installation

### macOS (Apple Silicon & Intel Universal)

**Recommended (no Gatekeeper warning):** run this command in **Terminal** — it downloads the SHA-256-verified release, installs **Phencord Installer** into `/Applications` without browser quarantine, and opens it automatically:

```sh
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | sh
```

**Manual DMG:** download `PhencordInstaller-macos-universal.dmg` from [Releases](https://github.com/aerosstube/phencord/releases) and drag **Phencord Installer** to **Applications**.

> [!NOTE]
> **If macOS says `"Phencord Installer" Not Opened` ("Apple could not verify..."):**
> Phencord is free and open-source without a paid Apple Developer ID certificate, so macOS Gatekeeper quarantines `.dmg` files downloaded through a browser. Use the Terminal command above, or clear quarantine once after dragging to **Applications**:
> ```sh
> xattr -dr com.apple.quarantine "/Applications/Phencord Installer.app"
> ```
> Alternatively, click **Done**, open **System Settings → Privacy & Security**, and click **Open Anyway**.

### Windows (`x86_64` & `arm64`)

- **GUI Installer (Recommended):** download standalone `PhencordInstaller-windows-x86_64.exe` (or `aarch64.exe`) from [Releases](https://github.com/aerosstube/phencord/releases) and double-click — no zip extraction required.
- **PowerShell script:**

```powershell
irm https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.ps1 | iex
```

### Linux (`x86_64` & `arm64`)

- **GUI Installer:** download `PhencordInstaller-linux-x86_64` (or `aarch64`) from [Releases](https://github.com/aerosstube/phencord/releases), run `chmod +x` and launch it.
- **CLI script:**

```sh
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | sh
```

### Inside Phencord Installer

1. If you do not have Discord Phoenix installed yet, click **Download Phoenix** to fetch and SHA-256-verify the official Discord Development build.
2. Select your Discord Phoenix installation and click **Install**.
3. Launch Discord Phoenix — you will find the **Phencord** section right inside **User Settings**.

### Installing a Specific Release Channel

To pick `beta` or `nightly` explicitly with the install scripts:

```sh
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | PHENCORD_CHANNEL=nightly sh
```

```powershell
# Windows PowerShell
$env:PHENCORD_CHANNEL = "nightly"; irm https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.ps1 | iex
```

---

## CLI Usage

The `phencord` CLI lets you inspect binaries, launch in Safe Mode, or manage installs from the terminal:

```sh
phencord check                          # Scan Discord Phoenix signatures & offsets
phencord install                        # Patch Discord Phoenix with Phencord
phencord uninstall                      # Cleanly restore stock Discord Phoenix
phencord run                            # Launch Discord Phoenix with Phencord
phencord safe                           # Launch in Safe Mode (plugins & themes paused)
phencord update --channel nightly       # Check Beta or Nightly releases
phencord download-phoenix               # Download & verify official Discord Phoenix
```

---

## Release Channels

Phencord ships two channels via GitHub Actions while Discord Phoenix is still in pre-release:

- **Beta** (`v0.x.y`) — tested versioned releases marked as `Latest` (default channel; does not notify or update to Nightly builds).
- **Nightly** (`v0.x.y-nightly.YYYYMMDD.<run>`) — automated prereleases built daily at `03:00 UTC` when `main` has new changes (or manually via `workflow_dispatch`).

You can switch channels anytime in Discord under **User Settings → Phencord → Updater → Release Channel**.

---

## Building From Source

### Prerequisites

- **Rust** (`stable` toolchain via [rustup](https://rustup.rs/))
- **Linux GUI Installer only:** `libwebkit2gtk-4.1-dev` and `libgtk-3-dev`

### Compile & Test

```sh
git clone https://github.com/aerosstube/phencord.git
cd phencord

cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace
```

### Package Local Installers

```sh
# macOS — builds dist/Phencord Installer.app + styled dist/PhencordInstaller-macos-universal.dmg
./scripts/package-macos.sh

# Linux — builds standalone dist/PhencordInstaller-linux-<arch> + tar.gz
./scripts/package-linux.sh
```

```powershell
# Windows — builds standalone dist/PhencordInstaller-windows-<arch>.exe + zip
./scripts/package-windows.ps1
```

---

## Workspace Architecture

| Path | Description |
|---|---|
| `crates/phencord-loader` | Injected native `cdylib` (`libphencord`) — GPUI Settings UI, `plugin_bus`, `theme_hook`, `native_input`, hot-reload |
| `crates/phencord-hook` | Atomic cross-platform ARM64 / x86_64 inline detour & `sret` hooking engine |
| `crates/phencord-sigscan` | `Mach-O` / `ELF` / `PE` binary parser, dynamic signature scanner, and install patcher |
| `crates/phencord-themes` | Vencord / BetterDiscord `.theme.css` parser & `ManaTheme` color applicator |
| `crates/phencord-backdrop` | Event-driven macOS Metal wallpaper backdrop & update toast renderer |
| `crates/phencord-runtime` | Sandboxed QuickJS runtime for custom user plugins |
| `crates/phencord-updater` | GitHub Releases (`stable`/`beta`/`nightly`) checker & verified Discord Phoenix downloader |
| `crates/phencord-common` | Cross-platform paths, atomic `0600` config & rotating logger, health registry |
| `crates/phencord-launcher` | Cross-platform CLI (`phencord`) |
| `crates/phencord-installer` | Native Vencord-style WebView GUI installer (`tao` + `wry`) with embedded standalone payload support |
| `plugins/` | All **180 built-in native Rust plugins** (`FakeNitro`, message pipeline, chat input, themes, voice, RPC, UI, etc.) |

---

## Frequently Asked Questions (FAQ)

### Does Vencord or BetterDiscord work on Discord Phoenix?
No. Vencord, BetterDiscord, Equicord, and Vesktop are built for Electron/Chromium Discord and cannot inject into Discord's new native GPUI client (**Discord Phoenix**). **Phencord** is built specifically as the native Rust **Vencord equivalent** and **BetterDiscord alternative** for Discord Phoenix.

### Are plugins loaded automatically or only when enabled?
All 180 built-in plugins ship inside Phencord (just like Vencord — no external plugin downloads required), and they are **strictly lazy**: a disabled plugin installs zero hooks and allocates zero runtime overhead until you toggle it on.

### Can I use existing Vencord / BetterDiscord `.theme.css` themes?
Yes. Drop `.theme.css` files into Phencord's `themes/` folder (or add direct HTTPS links in **Themes → Online Themes**) and Phencord maps standard Vencord/BetterDiscord CSS color variables onto Discord Phoenix's `ManaTheme` live with hot-reload.

### macOS says `"Phencord Installer" Not Opened` ("Apple could not verify...")
Because Phencord is an independent open-source project without a paid Apple Developer ID notarization certificate, macOS Gatekeeper blocks `.dmg` downloads coming from a web browser. Install via Terminal (`curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | sh`) to avoid Gatekeeper completely, or after dragging **Phencord Installer** from the DMG to **Applications**, run `xattr -dr com.apple.quarantine "/Applications/Phencord Installer.app"` (or allow it in **System Settings → Privacy & Security → Open Anyway**).

### What security protections does Phencord implement?
Phencord enforces SHA-256 verification strictly before archive extraction (blocking Tar-Slip symlinks and decompression bombs), disables `innerHTML` with a strict CSP in the GUI installer, restricts cloud/theme fetches to `https://` with SSRF blocking, keeps private config/logs at `0600` on Unix, and installs inline hooks atomically.

---

## Disclaimer

Client modifications are against Discord's Terms of Service. While Discord generally focuses enforcement on abuse, self-botting, and spam rather than harmless cosmetic mods, you use Phencord entirely at your own risk.

Phencord is an independent open-source project and is **not affiliated with, endorsed by, or associated with Discord Inc., Vencord, or BetterDiscord**.

---

## License

Licensed under the [MIT License](LICENSE).

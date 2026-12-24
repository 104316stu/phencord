<p align="center">
  <img src="assets/phencord.svg" width="84" height="84" alt="Phencord" />
</p>

<h1 align="center">Phencord</h1>

<p align="center">
  A native Rust mod for Discord Phoenix.
</p>

<p align="center">
  <a href="https://github.com/aerosstube/phencord/releases"><strong>Releases</strong></a> ·
  <a href="#install">Install</a> ·
  <a href="#cli">CLI</a> ·
  <a href="#release-channels">Release channels</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="LICENSE">MIT License</a>
</p>

Discord's native rewrite (Discord Phoenix, currently shipped on the `Discord Development` channel) drops Electron and Chromium completely in favor of Rust and GPUI. That breaks every existing client mod. Vencord, BetterDiscord, Equicord, and Vesktop all hook into Chromium and Webpack, so none of them can load into Phoenix.

Phencord injects a native Rust library directly into the Discord Phoenix binary. It renders settings tabs inside Discord's own GPUI tree (`Phencord`, `Plugins`, `Themes`, `Updater`, and `Backup & Restore`) and runs built-in plugins lazily without spinning up a browser runtime.

Currently tested on Discord Phoenix `2.0.102043`, `2.0.101991`, and `2.0.101686` across macOS, Windows, and Linux.

## Plugins, themes, and wallpapers

Phencord ships 145 working built-in plugins: native `FakeNitro`, `FixSpotifyEmbeds`, and `BetterYouTubeEmbeds` plus 142 sandboxed WebAssembly Component plugins compiled for Wasmtime/Pulley64, including `ClearURLs`, `MessageLogger`, `TextReplace`, `CustomCommands`, `AnonymiseFileNames`, `SilentTyping`, `OpenInApp`, `TypingTweaks`, and `VolumeBooster`. Plugins load lazily with zero idle overhead and attach zero hooks when disabled, and you can also drop in custom WASM plugins.

The other 16 catalog entries are clearly marked in the Plugins tab: 12 are unsupported on Discord Phoenix (they depend on Electron, React, or server-only internals), 4 are already built into Discord Phoenix, and 0 remain unimplemented placeholders.

For theming, drop standard Vencord or BetterDiscord `.theme.css` files into Phencord's `themes/` directory (or add HTTPS URLs under Online Themes). Phencord parses the CSS variables and patches `ManaTheme` live with hot-reload. On macOS (Metal) and Windows (Win32), you can also put a PNG, JPEG, or WebP wallpaper behind Discord's window with blur, dim, fit, and opacity controls. The backdrop redraws only when window geometry or settings change.

## Install

Download a standalone installer from [Releases](https://github.com/aerosstube/phencord/releases):

- macOS (`arm64` and `x86_64`): `PhencordInstaller-macos-universal.dmg`
- Windows (`x86_64` and `arm64`): `PhencordInstaller-windows-x86_64.exe` or `PhencordInstaller-windows-aarch64.exe`
- Linux (`x86_64` and `arm64`): `PhencordInstaller-linux-x86_64` or `PhencordInstaller-linux-aarch64`

Or install from a terminal. On macOS, the shell script places `Phencord Installer.app` into `/Applications` without browser quarantine and opens it automatically.

```sh
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.ps1 | iex
```

<details>
<summary>macOS says "Phencord Installer" cannot be opened</summary>

Phencord is ad-hoc signed without a paid Apple Developer ID certificate, so macOS Gatekeeper quarantines `.dmg` files downloaded through a browser. Use the `curl` command above, or drag `Phencord Installer.app` to `/Applications` and clear quarantine once:

```sh
xattr -dr com.apple.quarantine "/Applications/Phencord Installer.app"
```

You can also allow it under **System Settings > Privacy & Security > Open Anyway**.

</details>

Inside Phencord Installer, click **Download Phoenix** if you do not have `Discord Development` installed yet (it downloads the official build and verifies its SHA-256 before unpacking). Pick your Discord Phoenix installation, click **Install**, and open Discord. You will find Phencord inside **User Settings**.

## Release channels

While Discord Phoenix is still in pre-release, Phencord publishes two update channels on GitHub Releases:

`beta` (`v0.x.y`) is the default channel. It tracks versioned releases and ignores Nightly builds. `nightly` (`v0.x.y-nightly.YYYYMMDD.<run>`) builds automatically at 03:00 UTC whenever `main` changes, or on manual dispatch.

You can switch channels anytime under **User Settings > Phencord > Updater > Release Channel**, or pick `nightly` directly when installing from a terminal:

```sh
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | PHENCORD_CHANNEL=nightly sh
```

```powershell
# Windows (PowerShell)
$env:PHENCORD_CHANNEL = "nightly"; irm https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.ps1 | iex
```

## CLI

If you prefer managing installs from a terminal, `phencord` exposes the patcher, signature scanner, and Safe Mode launcher directly:

```sh
phencord check                      # Scan Discord Phoenix signatures and offsets
phencord install                    # Patch Discord Phoenix with Phencord
phencord uninstall                  # Restore stock Discord Phoenix
phencord run                        # Launch Discord Phoenix with Phencord
phencord safe                       # Launch with plugins and themes paused
phencord update --channel nightly   # Check Beta or Nightly releases
phencord download-phoenix           # Download and verify official Discord Phoenix
phencord init                       # Create default config and directories
```

## Build from source

You need the `stable` Rust toolchain from [rustup](https://rustup.rs/). Building the GUI installer on Linux also requires `libwebkit2gtk-4.1-dev` and `libgtk-3-dev`.

```sh
git clone https://github.com/aerosstube/phencord.git
cd phencord

cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace
```

Local packaging scripts write standalone installers into `dist/`:

- macOS: `./scripts/package-macos.sh`
- Linux: `./scripts/package-linux.sh`
- Windows: `./scripts/package-windows.ps1`

<details>
<summary>Repository layout</summary>

| Path | What lives here |
|---|---|
| `crates/phencord-loader` | Thin injected `cdylib` (`libphencord`) entrypoint that calls `phencord-host` |
| `crates/phencord-host` | Host runtime (`rlib`): GPUI UI, hooks, `plugin_bus`, hot-reload, WASM bridge |
| `crates/phencord-wasm-host` | Wasmtime/Pulley64 Component Model host, limits, and capability sandbox |
| `crates/phencord-wasm-build` | WASM Component builder and `plugins-manifest.json` packager |
| `crates/phencord-sdk` | Guest SDK for WASM plugins (plus `phencord-sdk-abi-v2`, `phencord-sdk-macros`) |
| `crates/phencord-hook` | ARM64 and x86_64 inline detour and `sret` hooker |
| `crates/phencord-sigscan` | Mach-O, ELF, and PE scanner and binary patcher |
| `crates/phencord-themes` | `.theme.css` parser and live `ManaTheme` applicator |
| `crates/phencord-backdrop` | macOS Metal / Win32 wallpaper backdrop and update toast |
| `crates/phencord-updater` | GitHub Releases checker, WASM bundle updater, and Phoenix downloader |
| `crates/phencord-common` | OS paths, `0600` config, rotating logs, health registry |
| `crates/phencord-launcher` | `phencord` CLI |
| `crates/phencord-installer` | Cross-platform WebView GUI installer (`tao` + `wry`) |
| `plugins/` | `plugins/wasm/` (142 WASM plugins), `plugins/fakenitro/`, `plugins/embeds/`, `plugins/catalog/` |

</details>

## Disclaimer

Client modifications violate Discord's Terms of Service. If losing your account would be a problem for you, do not use client mods.

Phencord is an independent open-source project and is not affiliated with or endorsed by Discord Inc., Vencord, or BetterDiscord.

## License

MIT. See [LICENSE](LICENSE).

# Phencord manual

[Install Phencord](../README.md#install) · [All plugins](PLUGINS.md)

- [Files and folders](#files-and-folders)
- [Themes](#themes)
- [When something goes wrong](#when-something-goes-wrong)
- [Remove everything](#remove-everything)
- [Automatic updates](#automatic-updates)
- [Beta and nightly](#beta-and-nightly)
- [Command line](#command-line)
- [Check a download](#check-a-download)
- [Build from source](#build-from-source)
- [Write a plugin](#write-a-plugin)
- [Repository layout](#repository-layout)

## Files and folders

Phencord keeps its settings, themes, plugins and log in one folder.

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\Phencord` |
| macOS | `~/Library/Application Support/Phencord` |
| Linux | `~/.local/share/phencord`, or `$XDG_DATA_HOME/phencord` |

| In this folder | What it is |
|---|---|
| `config.json` | All settings. Phencord reads it again as soon as it changes |
| `themes` | Your `.theme.css` files and unpacked built-in themes |
| `backgrounds` | Wallpapers, built-in theme backdrops and theme decorations |
| `plugins` | Your own `.wasm` plugins. The built-in ones are in `plugins/builtin` |
| `logs/phencord.log` | What Phencord did, with the newest lines at the end |
| `phoenix` | The Discord that the installer downloaded, on Windows and Linux. On macOS it is `Discord Phoenix.app` in Applications, or `Discord Development.app` if you had Phencord before version 0.3.13 |

The Phencord, Plugins and Themes pages in the settings have buttons that open these folders.

## Themes

Open **User Settings > Phencord Settings > Themes** to switch themes, add a picture or manage `.theme.css` files. **Sync Online Themes** downloads the links you saved under **Online Themes** into the `themes` folder. On Linux you cannot type in Phencord's text fields yet, so use the folder there. Only one theme can be on at a time, and changes to its file show up right away.

- **The file has to hold the whole theme.** `@import` is skipped. If a file only imports another one, use the address from that line.
- **Fonts never come from the web.** A theme can use one that is on your computer, named in `@font-face` with `src: local("Inter")`. On a Mac with Apple Silicon a TTF, OTF or TTC file in the `themes` folder works too, with `src: url("Inter.ttf")`.

### Built-in themes and wallpapers

Phencord ships with 12 built-in themes under **Local Themes**, with no download needed. On Windows and Macs with Apple Silicon, seven include a wallpaper under **With a wallpaper** (Cord Garden, Blue Hour, Northern Lights, Last Light, Rainy Evening, Above the Clouds and New Year), and five change colors only under **Colors only** (Midnight, Catppuccin Mocha, Tokyo Night, Gruvbox Dark and Catppuccin Latte). Between December 15 and January 25, **New Year** comes before the other themes so it is easy to find. On Linux, where wallpapers are not supported, all 12 built-in themes appear under **Colors only**, while **With a wallpaper**, **Add a picture**, **Wallpaper** and an empty **Yours** section are hidden.

**Default** hangs first and is Discord's own look, without a theme and without a wallpaper. A picture you chose yourself only hides, and **Show the wallpaper** brings it back. Your QuickCSS stays on.

Click a card to put a theme on, and click the active card again to take it off. The first time you turn on a built-in theme, Phencord unpacks its `.theme.css` into `themes/`, its wallpaper into `backgrounds/` and any decorations into `backgrounds/<theme>/`. A newer Phencord replaces these files with its own versions, but never one that you have edited.

When the active theme brings snow (`--phencord-bg-snow: 1` or `-phencord-effect: snow`), a **Snow** section appears at the top of **Local Themes** above the cards with up to two independent switches: **Falling snow** (where wallpapers are supported) and **Lying snow** (on all systems, including Linux). For themes without `--phencord-bg-snow: 1`, **Falling snow** stays under **Wallpaper** below the cards instead of appearing twice.

Below the cards on Windows and Apple Silicon Macs, while a wallpaper is active, the **Wallpaper** section lets you toggle **Show the wallpaper**, adjust **How much the window hides**, **Shade on the picture**, **Blur** and **Size** (Fill the window, Show all of it, Stretch), pick **Use another picture...** or click **Open Backgrounds Folder**. Changes made here are saved per theme under `theme_backdrops` in `config.json` (up to 64 themes) and override the theme's defaults without editing its file. Below **Wallpaper**, **Theme files** holds **Open Themes Folder**, **Load missing Themes** and **Edit QuickCSS**.

### Add a picture

On Windows and Macs with Apple Silicon, click **Add a picture** under **Yours** to pick a PNG, JPEG or WebP file from your computer (up to 32 MiB, decoded within a 128 MiB buffer and up to 16384 px per side, resized to at most 4096 px per side for display). Phencord copies the image into `backgrounds/`, samples its colors to create a matching dark and light `.theme.css` in `themes/` and puts it on right away.

Any PNG, JPEG or WebP picture you put directly into `backgrounds/` that no theme already uses also appears under **Yours** and becomes a theme when you click it. The Themes page lists up to 60 `.theme.css` files from `themes/` (up to 2 MiB each) and up to 60 pictures from `backgrounds/`. Subfolders under `backgrounds/<theme>/` used for theme decorations stay hidden from the picture list.

### Wallpaper variables

A `.theme.css` file can set wallpaper options inside `:root`, `.theme-dark` or `.theme-light` so dark and light mode can use different pictures or opacity. Per-theme tweaks saved in `theme_backdrops` override these values.

| Variable | Values and limits |
|---|---|
| `--phencord-bg-image` | Relative path inside the Phencord folder, for example `"backgrounds/lake.webp"` or `url("backgrounds/lake.webp")`. Paths outside the Phencord folder are ignored |
| `--phencord-bg-opacity` | Surface opacity over the wallpaper, `0.0` to `1.0` in CSS (`0.1` to `1.0` in `config.json`, default `0.72`). Higher is more solid |
| `--phencord-bg-dim` | Dark shade over the wallpaper, `0.0` to `1.0` (default `0.35`). `0` keeps full picture brightness |
| `--phencord-bg-blur` | Blur radius in pixels, plain number or with `px`, `0` to `64` (default `0`) |
| `--phencord-bg-fit` | `"cover"` (default), `"contain"` or `"stretch"`. Quotes are optional |
| `--phencord-bg-snow` | `1` to let snow fall in front of the wallpaper while Discord is in front, or `0` to turn it off. Stays off automatically when the OS Reduce Motion setting is on, unless you flip **Falling snow** yourself |

### Pictures and snow in element rules

Element rules can place local pictures in `::before` and `::after` with `content: url("...")` (double quotes, single quotes or unquoted, up to 512 bytes). The path must stay inside the Phencord folder (no `http:`, `https:`, `file:`, leading slash, backslash or drive letter) and point to a regular PNG, WebP or JPEG file up to 16 MiB and 8192 px per side, checked by its header once when the theme loads.

Use `object-fit: fill` (default), `contain` or `cover` (only valid on `::before` and `::after`). If `width` or `height` is omitted and not fixed by `min-*`, `flex-grow` or opposite insets, the picture fills `100%` along that axis. Pictures follow position, size, insets, padding, `border-radius`, `opacity` and `display: none`, and never catch clicks, hover or scrolling.

Add `-phencord-effect: snow;` to a `::before` or `::after` rule with a picture to turn it into a snow drift along the host element's upper edge. Inside the picture, the edge sits `-top` points below its top, so snow rises above the edge and drips hang below it. Phencord needs only this one picture of the full drift and draws every stage of its growth from it, so the snow in it should be light and its shadow dark. That works for pictures of up to 38 points in height with no more than 24 of them below the edge, larger snow is stretched as it grows. To vary the cap picture across instances of the same selector (such as `#guild::after`), add `-phencord-pick: url("a.webp"), url("b.webp"), url("c.webp");` (1 to 32 `url(...)` entries) on the same `::before` or `::after` rule; each path is validated like `content: url(...)` and one picture is chosen deterministically from the element's instance key, falling back to `content` when none is available.

Add `-phencord-effect: snowman;` to a picture in the other of the two, `::before` or `::after`, of the same element, and Phencord's own snowman stands on the drift in its place. He is as high as your picture, which is 46 by 63 points in **New Year**. He looks at the mouse when it is near and hops when somebody clicks on him. A quick swing of the mouse through him makes him fall to pieces, and a few seconds later he puts himself together again. Your picture is shown while **Lying snow** is off or Reduce Motion is on. Any other value, or using `-phencord-effect` without a picture or outside `::before` and `::after`, is rejected as a rule error.

**Falling snow** (`snow`, default `false`) and **Lying snow** (`lying_snow`, default `true`) in `backdrop` and `theme_backdrops` control the two effects independently and take effect immediately without restarting. With both on, drifts begin with nothing and grow to full height in 14 seconds while Discord is in the foreground: first a thin layer, then hills, then drips. A drift that appears later is as deep as the others are by then. With **Falling snow** off and **Lying snow** on, or without a wallpaper for the snow to fall on, as on Linux, new drifts start full, still sweep into falling white grains, and regrow at the same rate while Discord is in front; existing drifts keep their current depth without jumping when **Falling snow** is toggled. Turning **Lying snow** off hides `-phencord-effect: snow` drifts completely (no hitboxes or listeners) while leaving plain decorative pictures such as the garland, snowman and hat intact. Moving the mouse across a drift sweeps snow into falling white grains, and on narrow elements under 64 points wide such as server icons, entering the element drops the cap at once. Phencord remembers up to 128 drifts, and keeps the pictures of their growth in `cache/snow`. When Reduce Motion is enabled in the OS, falling snow stays off and lying snow stays full and static with no falling grains unless **Lying snow** is turned off. Drifts and grains never block clicks, scrolling or menus, and the snowman keeps only a left click on himself.

```css
#user-panels::after {
  content: url("backgrounds/new-year/snow-card.webp");
  position: absolute;
  left: -4px;
  right: -4px;
  top: -16px;
  height: 30px;
  object-fit: fill;
  -phencord-effect: snow;
}
```

### New Year theme

Between December 15 and January 25 (local time), **New Year** hangs right after **Default** on **Themes**. Once per winter on macOS and Windows, Phencord puts it on automatically at startup (skipped in Safe Mode and if it is already active), dressing Discord with a dark and light knitted sweater wallpaper, garland, hat, falling snow, lying snow, and a snowman on the message box who looks at your mouse. On Linux it does not turn on automatically, though you can still choose **New Year** under **Colors only** for its colors and **Lying snow**.

Phencord saves your previous theme and wallpaper under `holiday.before` in `config.json`. Once the wallpaper has drawn and after a 4-second pause so you can see it, a **Happy New Year!** card in the bottom-right corner asks whether to keep it.

- Click **Keep It On** to keep the New Year theme until the holidays are over. The first time Discord starts after January 25, Phencord takes it off and brings back the theme and wallpaper you had before.
- Click **Take It Off** (or close the card) to restore your previous theme and wallpaper right away.
- Pick any other theme, or **Default**, under **User Settings > Phencord Settings > Themes** to dismiss the card and keep your choice. What you choose yourself also stays after January 25, even if it is **New Year**.
- Close Discord without answering, and Phencord restores your previous theme and wallpaper automatically the next time Discord starts, without asking again that winter.

Outside the holidays, or after taking it off, you can turn **New Year** on or off anytime under **Themes > Local Themes** (**With a wallpaper**, or **Colors only** on Linux).

## When something goes wrong

- **Phencord is broken.** Open the installer. It checks whether all files are there and whether it recognizes this build of Discord. Then it tells you what is wrong and offers to repair it. If Discord is open, the installer closes it for the repair and starts it again.
- **Phencord is gone after a Discord update.** Open the installer and click **Install Phencord**. Your settings are still there.
- **Discord does not start or looks wrong.** In the installer, choose **More**, then **Start without plugins**. If Discord is fine this way, a plugin, a theme or the wallpaper is to blame. In this mode Phencord's own pages are missing too, so close Discord and open `config.json` in the [Phencord folder](#files-and-folders). Under `plugins`, change the value of a plugin to `false`, or change `active_theme` to `null`. FakeNitro and the wallpaper each have their own `enabled` setting, under `fake_nitro` and `backdrop`. Then start Discord as usual.
- **The wallpaper is gone.** While windows of several accounts are open, Phencord hides it. It comes back when only one is left.
- **A plugin does nothing.** Look it up in [the list](PLUGINS.md), which says what works on which system.
- **Something else.** [Open an issue](https://github.com/aerosstube/phencord/issues/new/choose). Name your system and add the lines from `logs/phencord.log` around the time of the problem. Read them before you post them.

## Remove everything

1. In the installer, choose **More**, then **Uninstall**. This takes Phencord out of Discord Phoenix. On Windows it also takes Discord Phoenix out of the Start menu and the list of installed apps.
2. Delete the [Phencord folder](#files-and-folders). It holds your settings, your themes, your own plugins and the log. On Windows and Linux it also holds the downloaded Discord Phoenix.
3. On macOS, move **Discord Phoenix** (**Discord Development** if you had Phencord before version 0.3.13) and **Phencord Installer** from Applications to the Trash. Then open **Keychain Access** and delete the certificate **Phencord Local Signer** with its key.
4. If you used the terminal command, delete the shortcuts **Phencord** and **Phencord (Safe Mode)** from the Start menu on Windows, or the folder `~/.local/opt/phencord` on Linux.

To keep Discord Phoenix without Phencord on a Mac, replace the changed copy with a fresh one from Discord after the first step.

```sh
"/Applications/Phencord Installer.app/Contents/MacOS/phencord" download-phoenix
```

## Automatic updates

Open **User Settings > Phencord Settings > Updater** to control automatic checks under **Automatic checks**.

- **Look for updates by itself** (`updates.auto_check`, on by default) checks 2 seconds after Discord starts and periodically while Discord stays open. When turned off, the updater thread stays parked and sends no requests.
- **How often** (`updates.check_every_hours`, default `1`) lets you choose **Every hour** (`1`), **Every 6 hours** (`6`) or **Once a day** (`24`). In `config.json` you can set any whole number from `1` to `168` hours (one week); values outside that range are clamped. Each cycle adds random jitter of up to one twelfth of the interval, capped at 15 minutes.
- **After sleep.** On macOS and Windows, waking the computer runs an overdue check after a 5-second delay so the network can reconnect. On Linux, waits are capped at 15-minute slices so overdue checks still run after resume.
- **Get notified when an update is available** (`updates.notify_on_update`, on by default) shows a bottom-right card tinted with your active theme and wallpaper when a new Phencord or Discord build is ready. Dismissing a version keeps it quiet for the rest of that run and until a newer release ships. Clicking **Check for Updates** checks right away and resets the timer.

## Beta and nightly

Phencord has two update channels. **Beta** is the default and gets the numbered releases. **Nightly** is built from `main` once a day if something has changed since the last release. It is for trying things out.

Switch in **User Settings > Phencord Settings > Updater > Release channel**, or install a nightly from the terminal.

```sh
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | PHENCORD_CHANNEL=nightly sh
```

```powershell
# Windows, PowerShell
$env:PHENCORD_CHANNEL = "nightly"; irm https://raw.githubusercontent.com/104316stu/phencord/main/scripts/install.ps1 | iex
```

## Command line

Everything the installer does also works without its window, through the `phencord` program. It is not on the `PATH`, so use its full path.

| System | Path |
|---|---|
| Windows | `%LOCALAPPDATA%\Phencord\bin\phencord.exe` |
| macOS | `/Applications/Phencord Installer.app/Contents/MacOS/phencord` |
| Linux | `~/.local/opt/phencord/phencord` after the terminal command, `~/.local/share/phencord/bin/phencord` after the installer |

```sh
phencord download-phoenix           # Download Discord Phoenix from Discord and check it
phencord install                    # Add Phencord to it and restart Discord if it is open
phencord run                        # Start Discord with Phencord
phencord safe                       # Start with plugins and themes off
phencord uninstall                  # Take Phencord out again
phencord check                      # Show what Phencord recognizes in this Discord build
phencord update --channel nightly   # Look for a newer release
phencord init                       # Create the folders and a default config
```

## Check a download

Every release includes a file named `checksums.sha256` with the SHA-256 of every other file. Use it to check that a download is not damaged. The terminal commands and the updater inside Discord do this automatically.

```powershell
# Windows, PowerShell
Get-FileHash .\PhencordInstaller-windows-x86_64.exe
```

```sh
shasum -a 256 PhencordInstaller-macos-universal.dmg   # macOS
sha256sum PhencordInstaller-linux-x86_64              # Linux
```

## Build from source

You need the `stable` Rust toolchain from [rustup](https://rustup.rs/) with the target for the plugins. On Linux the installer also needs `libfontconfig1-dev`, `libxkbcommon-dev` and `libxkbcommon-x11-dev`.

```sh
git clone https://github.com/aerosstube/phencord.git
cd phencord
rustup target add wasm32-unknown-unknown

cargo run --release -p phencord-wasm-build   # the 150 WebAssembly plugins
cd target/wasm-plugins
tar -czf phencord-plugins-wasm.tar.gz plugins-manifest.json *.wasm
cd ../..
```

In PowerShell, write `(Get-ChildItem *.wasm).Name` instead of `*.wasm`. On a Mac, leave out the `tar` line, because `package-macos.sh` packs the plugins itself. After that, the script for your system builds the rest and puts the installer in `dist/`. If you skip the steps above, the installer contains only FakeNitro.

| System | Script |
|---|---|
| Windows | `./scripts/package-windows.ps1` |
| macOS | `./scripts/package-macos.sh` |
| Linux | `./scripts/package-linux.sh` |

Before a pull request, run the checks from [CONTRIBUTING.md](../CONTRIBUTING.md).

## Write a plugin

Plugins are written in Rust and built into one `.wasm` file. The example below writes `brb` out in full. In a clone of the Phencord repository, create a folder `plugins/wasm/brb` with two files.

`Cargo.toml`

```toml
[package]
name = "phencord-plugin-brb"
version.workspace = true
edition.workspace = true
license.workspace = true

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
phencord-sdk.workspace = true
serde_json.workspace = true
```

`src/lib.rs`

```rust
use phencord_sdk::{Cx, NoSettings, Plugin, PluginError, PluginManifest, Verdict};
use serde_json::Value;

#[phencord_sdk::plugin(
    id = "brb",
    name = "Brb",
    description = "Writes brb out in full",
    authors = ["you"],
    needs = [OutgoingMessage],
)]
#[derive(Default)]
pub struct Brb;

impl Plugin for Brb {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        Brb::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, NoSettings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_outgoing_message(&mut self, _cx: &mut Cx<'_, NoSettings>, message: &str) -> Verdict {
        let Ok(mut message) = serde_json::from_str::<Value>(message) else {
            return Verdict::Pass;
        };
        if message["content"] != "brb" {
            return Verdict::Pass;
        }
        message["content"] = "be right back".into();
        Verdict::Modified(message.to_string())
    }
}
```

Build it and copy `brb.wasm` into Phencord's `plugins` folder. It appears on the Plugins page, turned off.

```sh
cargo run --release -p phencord-wasm-build -- --plugin brb --out my-plugins
```

A plugin gets only the permissions it lists in `needs`. Sign-in keys stay out of its reach: in the events from Discord, every field called `token` or ending in `_token` is empty. The [141 built-in WebAssembly plugins](../plugins/wasm) are the best examples, and [`wit/`](../wit) describes the whole interface.

## Repository layout

| Path | What lives there |
|---|---|
| `crates/phencord-loader` | The thin library that Discord loads. It hands over to `phencord-host` |
| `crates/phencord-host` | Settings pages, hooks, events, plugins, everything that runs inside Discord |
| `crates/phencord-wasm-host` | The sandbox of the WebAssembly plugins, their limits and permissions |
| `crates/phencord-wasm-build` | Builds the plugins and `plugins-manifest.json` |
| `crates/phencord-sdk` | What a plugin is written with (plus `phencord-sdk-abi-v2` and `phencord-sdk-macros`) |
| `crates/phencord-hook` | Redirects functions of Discord on ARM64 and x86_64 |
| `crates/phencord-sigscan` | Finds these functions in Discord's program and patches it on disk |
| `crates/phencord-themes` | Reads `.theme.css` and changes Discord's color table |
| `crates/phencord-backdrop` | The wallpaper window and the update notice |
| `crates/phencord-updater` | Looks for releases, downloads Phoenix |
| `crates/phencord-common` | Paths, settings, log |
| `crates/phencord-processes` | Closes an open Discord Phoenix |
| `crates/phencord-launcher` | The program `phencord` |
| `crates/phencord-installer` | The installer window |
| `crates/phencord-setup` | Adds Phencord to the usual Discord on Windows |
| `plugins/` | `plugins/wasm/` with 150 plugins, `plugins/fakenitro/` |

[AGENTS.md](../AGENTS.md) goes deeper into how the parts work together.

# Phencord — Agent & Developer Guide

Phencord is a cross-platform (`macOS arm64 + x86_64`, `Windows x86_64 + arm64`, `Linux x86_64 + arm64`) native Rust mod loader for **Discord Phoenix** (Discord's `Stable` channel, the only one that is supported since v0.3.13). It injects a thin native library (`libphencord.dylib` / `phencord.dll` / `libphencord.so`) into the GPUI-based Discord binary, delegates runtime logic to `phencord-host`, renders native Vencord-style Settings tabs directly inside Discord's GPUI tree, runs **151 built-in plugins** (native `FakeNitro` plus **150** sandboxed WebAssembly Component plugins via Wasmtime/Pulley64), applies `.theme.css` themes onto `ManaTheme`, and renders a zero-idle native wallpaper backdrop (Metal on macOS, Win32 on Windows).

> `CLAUDE.md` and `GEMINI.md` are symlinks to this file. Keep all repository-wide instructions here so every AI agent reads the exact same source of truth.

---

## 1. Architecture & Core Flows

### Crate Dependency Overview

```text
phencord-installer (one window on GPUI, embeds loader + launcher + WASM bundle in release)
phencord-setup     (console program for Windows, runs scripts/install-main.ps1)
phencord-launcher  (CLI: check | run | safe | init | install | uninstall | update | apply-update | download-phoenix)
  ├── phencord-common     (paths, atomic config, rotating 0600 logs, health registry)
  ├── phencord-processes  (closes an open Discord Phoenix)
  ├── phencord-sigscan    (Mach-O / ELF / PE parsers, signature locators, binary patcher)
  └── phencord-updater    (GitHub Releases beta/nightly checker, WASM bundle updater, Phoenix full.distro downloader)

phencord-loader (thin injected cdylib: libphencord.dylib / phencord.dll / libphencord.so)
  └── phencord-host (rlib runtime)
        ├── phencord-common
        ├── phencord-sigscan
        ├── phencord-hook       (ARM64 + x86_64 inline detour & sret hooker, W^X memory, thread park)
        ├── phencord-themes     (.theme.css parser, color math, live ManaTheme applicator)
        ├── phencord-backdrop   (macOS Metal & Windows Win32 wallpaper backdrop, safe image decoder, oneko, update toast)
        ├── phencord-updater
        ├── phencord-wasm-host  (Wasmtime Pulley64 Component Model host, grant checks, limits, circuit breaker)
        └── plugins/fakenitro/  (native FakeNitro plugin compiled into phencord-host)

WASM plugin toolchain & SDK:
  phencord-wasm-build  (builds plugins/wasm/* into WebAssembly Components + plugins-manifest.json)
  phencord-sdk         (guest & native-testable SDK for WASM plugins)
  phencord-sdk-abi-v2  (isolated wasm32 wit-bindgen bindings for phencord:plugin/plugin-v2@0.3.0)
  phencord-sdk-macros  (#[plugin], #[plugin_v2], #[derive(Settings)] proc-macros)
  wit/                 (WIT contracts: phencord-plugin.wit, wit/v2/, wit/v3/)
  plugins/wasm/*       (150 sandboxed WebAssembly Component plugin crates)
```

### Runtime Lifecycle Inside Discord Phoenix

1. **Injection & Bootstrap (`crates/phencord-loader/src/lib.rs` -> `crates/phencord-host/src/bootstrap.rs`):**
   - `phencord-loader` is a thin `cdylib` (`__mod_init_func` / `.init_array` on Unix, `DllMain` + `QueueUserAPC` and `phencord_entry` on Windows) that calls `phencord_host::boot()`.
   - `phencord_host::boot()` runs `bootstrap_entry()` synchronously on Discord's main thread during process start-up: it loads `PhencordConfig` (`phencord-common`), verifies safe-mode flag, initializes rotating `0600` logging, and opens a live image view of the running Discord Phoenix binary (`BinaryImage::current_process()`), without the function and relocation tables only a scan needs.
   - Runs signature scan (or loads the cached report named after `sig_cache_key()` and gated by `SCAN_SCHEMA_VERSION`) to locate GPUI widget constructors, User Settings sidebar/content/overlay hooks, `ManaTheme` color table, message/voice/capability functions, plugin hooks, actions, menus, and icon tables, installs the Settings and `ManaTheme` hooks, chooses the enabled WASM plugins and attaches the hooks they need (`wasm_bridge::choose_for_boot()`), then spawns the `phencord-bootstrap` thread for deferred UI/runtime startup (native input, themes, backdrop, file watcher, cleanup after updates, executable SHA-256, update check). Keep heavy work out of the synchronous phase: Discord's `main()` waits for it, and the `startup_timings` line in the log shows how long.
2. **Native GPUI Settings UI (`crates/phencord-host/src/{settings,gpui,native_input}/`):**
   - `settings/` hooks Discord's User Settings sidebar builder, settings page router, outer overlay renderer, and `drop_in_place::<HostState>` (`locate_settings/host_drop.rs`) so closing Settings by cross or `Escape` clears menus and keyboard capture even while another overlay stays open. It caches live `*mut Window` / `*mut App` pointers only while Settings is open and validates window liveness (`is_window_alive()`) before every UI refresh.
   - `gpui/` builds native GPUI `RawDiv` / `Builder` / `Action` trees matching Discord's own column width and spacing (`builder_page.rs`): `Phencord` (top board in `page_board.rs`), `Plugins`, `Themes` (`page_gallery.rs` with top `Snow` section, cards, `Wallpaper`, `Theme files`, plus `file_img.rs`), `Updater` (`page_updater.rs`), `Backup & Restore`, and unified `680 pt` modal windows (`modal_window.rs`) for plugins, FakeNitro and themes.
   - `native_input/` captures OS keyboard input (macOS `NSEvent` monitor / Win32 hooks) strictly while an input field inside Phencord Settings is focused, enforces UTF-8 length caps, and blurs on outside capture-phase clicks, OS mouse-down clicks (without swallowing them, gated by `FOCUS_GEN` / `blur_if_unchanged`), Settings close, or tab switch.
3. **Lazy Plugin System (`plugins/{api,fakenitro,wasm}/` + `crates/phencord-host/src/{plugin_bus,plugins,wasm_bridge,wasm_v2_io}/` + `phencord-wasm-host`):**
   - **151 built-in plugins**: native `FakeNitro` plus **150** sandboxed WebAssembly Component plugins under `plugins/wasm/*` executed via Wasmtime/Pulley64 in `phencord-wasm-host` (supports `@0.1.0`, frozen `@0.2.0`, and `@0.3.0` WIT ABIs). Users can also drop in custom WASM plugins.
   - Plugins that Phoenix has no place for were removed, but settings files still name them. Never give an id from `REMOVED_IDS` (`crates/phencord-host/src/plugins/tests_inventory.rs`) to another plugin, or it starts switched on for these people.
   - `plugin_bus/` and `wasm_bridge/` dispatch events only to **enabled** plugins. Disabled plugins attach zero hooks and perform zero background work.
   - A plugin switched on later needs no restart: the Gateway observer and the hook on incoming messages are attached even while all plugins are off. `phencord-wasm-host/src/session/` keeps the `READY` and `READY_SUPPLEMENTAL` of every signed-in account and the member list that is open (`session/list.rs`), and `host/heard.rs` the last 400 messages Discord read, up to 1 MiB. (Not without plugin files, not in Safe Mode, and not on Linux, where the scanner does not find the observer.) A plugin that starts gets the accounts brought up to date (`Session::events()`), before anything else in its inbox, and then the messages through `on_incoming_message_v2`. Those are on the screen already, so its answer changes nothing, and `helpers::was_read_before` tells them from new ones. The changes themselves are never sent again, because plugins answer some of them with a notice or a request. Longer than 400 KB, `READY` reaches plugins as Discord itself splits it, with a `GUILD_CREATE` per server (`session/parts.rs`). A hook call does not wait until its plugin has read all of these, only for the server its message is from.
   - A manifest may ask only for the Gateway events in `ALLOWED_GATEWAY_EVENTS` (`crates/phencord-sdk/src/types_v2.rs`). The builder and the host refuse any other.
   - Discord keeps its finished lists (channels, members, friends) in a worker and looks at them again only after a change in the client or once a minute. A hook that changes what such a list is built from has to make the worker build it anew, see `plugin_bus/hidden_channels_hooks.rs` and `actions/lists.rs`.
   - Set `requires_restart` on a plugin or a setting only if it really works only after a restart: a change then raises the amber `Restart required!` banner (`wasm_bridge/restart.rs`).
   - WASM plugins start off Discord's threads: `phencord-wasm-worker` compiles and starts the chosen ones (`LivePlugins::start_chosen()`), those that hide something from other people first. Until such a plugin runs, typing, activities and the badge stay hidden (`awaits_plugin_with()`).
   - What a plugin gets without a verdict goes through its inbox (`host/inbox.rs`), also from before its start: gateway events, REST answers Discord got, and answers to its own requests. `phencord-wasm-events` hands them over, and a hook call brings its plugin up to date first. A frame (`on_ui`, `on_ui_text`) does not wait for a plugin with a long message: it repeats the last answer for the same element, and one more frame follows. On Linux nobody can ask Discord for a frame, so there new data shows with the next one Discord draws.
   - `plugins/fakenitro/` (`hooks.rs` + safe `incoming.rs`/`outgoing.rs`/`state.rs`/`verdict.rs`) hooks `UserCapabilities` (using `#[repr(C, align(16))]` `AlignedCaps`), emoji/sticker sending, Nitro themes, and streaming quality gates.
4. **Live Themes, Gallery, Holiday Mode & Native Backdrop (`crates/phencord-host/src/{gallery,holiday.rs,lying_snow,theme_hook,theme_fonts,theme_node,theme_paint,wallpaper.rs,watcher.rs,window_backdrop.rs}` + `phencord-themes` + `phencord-backdrop`):**
   - `phencord-themes` embeds 12 built-in themes (`built_in.rs`, seven with wallpapers and New Year decorations), parses Vencord/BetterDiscord `.theme.css` files with cycle/DAG Billion-Laughs protection (`MAX_RESOLVED_LEN`), validates `content: url(...)` pseudo-element images once at load time (`elements/images.rs`), computes semantic colors, and patches Discord's `ManaTheme` table via immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
   - `gallery/` manages the Themes wall (`mod.rs`, hiding wallpaper/picture sections when `!supports_wallpaper()`, with the cards everybody has in `own.rs`: `Default`, which is Discord's own look, always first, and `New Year` after it Dec 15 - Jan 25), unpacks built-in theme assets when somebody puts a theme on and at the start for the active one, replaces files from an older release (known by their fingerprints in `phencord-themes/src/shipped.rs`) and never one the user edited, hides `backgrounds/<theme>/` from user pictures, generates dark/light `.theme.css` files from user pictures in OKLab (`from_picture.rs`), renders 2x PNG preview cards asynchronously into `cache/theme-cards` via `phencord-backdrop/src/card.rs`, and unpacks the `Phencord` board/bird assets into `cache/board/` (`board.rs`).
   - `holiday.rs` (backed by `phencord-common/src/holiday.rs`) puts on `new-year.theme.css` once per winter between Dec 15 and Jan 25 local time on macOS and Windows (skipped in Safe Mode), remembers the old look in `holiday.before` until answered and in `holiday.after` until the first start after Jan 25, which brings it back, shows the `Happy New Year!` card 4 s after the wallpaper draws, queues other toasts behind it via `after_the_question()`, and reverts on the next boot if Discord closed unanswered. `lying_snow/` (`pile.rs`, `geom.rs`, `state.rs`) implements interactive `-phencord-effect: snow` drift growth in 14 s, mouse sweep, falling grains, and `<64 pt` icon `drop_all`, wired through `ui_tap/{listen/snow.rs,refresh.rs}` and `gpui/pseudo_snow.rs` with its own `Lying snow` switch (`lying_snow`). Discord puts pictures on whole pixels, so growing snow never moves: `phencord-backdrop/src/snow_stages.rs` draws every stage of a drift from the one picture of the theme, `lying_snow/pictures.rs` keeps them in `cache/snow` (raise its `VERSION` when they look different), and one stage fades in over the other. `lying_snow/{snowman.rs,state/men.rs}` + `gpui/pseudo_snowman.rs` + `ui_tap/listen/snowman.rs` are the living snowman (`-phencord-effect: snowman`).
   - `phencord-backdrop/src/macos/` attaches an event-driven `CAMetalLayer` behind Discord's window with zero idle redraws (with Win32 backdrop/toast in `windows/` + `render_cpu.rs`); `snow.rs` + `{macos,windows}/snow.rs` render falling snow (respecting `prefers_less_motion()`); `picture.rs` guards decoding and header-checks decorations (`check_picture_header`); `toast/{skin,canvas,win_card}.rs` tint update/holiday cards from the active theme (`wallpaper::card_look`) and cropped wallpaper with WCAG contrast; `oneko/` renders the optional companion sprite.
   - The wallpaper shows only because Discord lets it through, on macOS arm64 and Windows x64. `window_backdrop.rs` tells Discord's own window not to wipe its frames with a solid color (`PlatformWindow::set_background_appearance`) and on Windows also takes away the solid layer Discord keeps under its contents, with the switch Discord made for its in-game overlay. That window may be see-through only while the wallpaper lies behind that very one, and not behind a call in a window of its own: the host names it with `phencord_backdrop::show_through`, the wallpaper goes there and stays (`host_window.rs`), and the drawn callback brings the host back to switch the window. `phencord-themes` marks the backgrounds of the main screen in `ManaTheme` (`BACKDROP_MARKS`, including `0xFA` on `background-base-low` for the account panel and cards), `ui_tap/under_panel.rs` pads the channel list and reports account-panel bounds, and `theme_paint/backdrop.rs` gives each marked rectangle the alpha its place needs while keeping settings, menus and pop-ups solid. `wallpaper.rs` merges theme `--phencord-bg-*` overrides with per-theme `theme_backdrops` tweaks.
   - Hot-reload file watcher in `crates/phencord-host/src/watcher.rs` watches config/themes while explicitly excluding `plugin-data/`.
   - `self_update/{scheduler,worker,platform}.rs` runs a Condvar-parked `phencord-updater` thread that checks 2 s after boot, then every `check_every_hours` (`1..=168`, default `1`) plus random jitter (up to `every / 12`, max 15 min) using `max(wall, mono)` elapsed time, wakes on `NSWorkspaceDidWakeNotification` (macOS) / `WM_POWERBROADCAST` (Windows) with a 5 s settle delay (15-min slices on Linux), and deduplicates per-run toasts by `NotificationKey`.
   - On macOS `self_update/sign_in.rs` hands Discord's keychain record over during an update inside Discord. Without a certificate from Apple macOS opens such a record only for the exact program that wrote it, so the old Discord starts the staged one with `PHENCORD_TAKE_OVER_SIGN_IN` and sends it the record through a socket, and the new one makes it its own before Discord's `main`. The two can have different versions of Phencord inside, so the variable, the message and the answer never change. `self_update/permissions.rs` clears the permissions of macOS that a new signature has left without effect.
5. **Installer, Patcher & Updater (`phencord-installer` + `phencord-launcher` + `phencord-sigscan/src/patcher/` + `phencord-updater`):**
   - `patcher/` performs reversible binary patching: Mach-O `LC_LOAD_DYLIB @executable_path/libphencord.dylib` injection + ad-hoc signing on macOS, `LD_PRELOAD` wrapper + `.phencord-orig` backup on Linux, and PE import/side-by-side DLL placement on Windows.
   - `phencord-installer` shows one window on GPUI with one main button for what is needed next. `model.rs` is what the window knows, `screens/` turns it into words, buttons and a picture, `view.rs` and `sheet.rs` draw them, `picture/` paints the bird, and `work/` runs each command on a thread of its own. It compares an installed Phencord with itself (`BUILD_STAMP`, plugin files, scan report), and it closes an open Discord Phoenix before it changes it and starts it again afterwards. It supports self-contained embedded loader/launcher (`cfg(phencord_embedded_payload)`) and WASM bundle (`cfg(phencord_embedded_wasm_plugins)`), and downloads/verifies official Discord Phoenix `full.distro` archives via `phencord-updater/src/phoenix/`.
   - `phencord-updater` resolves GitHub Releases across `beta` (`v0.x.y`) and `nightly` (`v0.x.y-nightly.YYYYMMDD.<run>`) channels with SemVer 2.0.0 ordering and SHA-256 verification (`github/`), manages verified WASM plugin bundles (`wasm_bundle/`), and handles Phoenix downloads (`phoenix/`).

---

## 2. Workspace & Module Map

### Crates

| Path | Key Files & Responsibilities |
|---|---|
| `crates/phencord-common` | `paths.rs` (`PhencordPaths`, symlink-safe `resolve_contained`, `lock_for_changes` against a second installer), `config.rs` (`PhencordConfig`, `UpdateConfig` with `check_every_hours`, sanitization, atomic `0600` save), `backdrop_config.rs` (`BackdropConfig`, `BackdropTweak` / `theme_backdrops`, `lying_snow`), `holiday.rs` (`Holiday`, `holidays_of`), `logging.rs` (rotating `0600` logger), `health.rs` (subsystem status registry), `private_file.rs` (atomic `0600` cache files, `FileStamp`), `exe_hash.rs` (`stat`-cached executable SHA-256), `local_time.rs`, `discord.rs` (`DISCORD_CHANNEL`, `DISCORD_COPY_NAME`, the only place with both), `windows_shell/` (shortcuts and the list of installed apps) |
| `crates/phencord-processes` | `lib.rs` (closes an open Discord Phoenix, for the installer and the launcher). The library inside Discord must not depend on it, not even through a feature of another crate: the packaging scripts build everything with one `cargo` command, and that joins the features |
| `crates/phencord-hook` | `lib.rs` (`InlineHook::attach_into`, `attach_sret_into`, atomic trampoline publication), `arm64.rs` (ARM64 instruction relocation & trampoline builder), `x64.rs` (`iced-x86` decoder/relocator), `slot.rs`, `memory/` (W^X page protection, thread parking, icache flush) |
| `crates/phencord-sigscan` | `lib.rs`, `image.rs` (`BinaryImage`), `build_id.rs` (linker build id, `sig_cache_key()`), `sig_cache.rs` (signature cache files, pre-warmed by the installer, `phencord check`, and `phencord apply-update` while the old Discord closes), `macho.rs`, `elf.rs`, `pe.rs`, `imports.rs`, `arch_arm64.rs`, `arch_x64.rs`, `func_decode/`, `index/` (one walk per `locate_all()` notes every call, code reference, pointer, and panic location for all searches), `locate/` (`locate_all()`, `SCAN_SCHEMA_VERSION` = 56), `locate_settings/` (incl. `host_drop.rs` proving `drop_in_place::<HostState>` via `TypeId` + `dyn Any` vtable), `locate_gpui/` (incl. `ui_tap/keep_boxes.rs`, `paint_mouse_listeners` move/exit offsets, `img_file_kind*.rs`, `img_object_fit*.rs`), `locate_fakenitro/`, `locate_plugins/`, `locate_actions/`, `locate_menus/`, `patcher/` (reversible OS patching) |
| `crates/phencord-themes` | `aliases.rs`, `built_in.rs` (12 embedded themes, wallpapers and decorations), `shipped.rs` (fingerprints of every released version of these files: add the new one when a file changes and keep the old ones, a test names the line), `css/` (`.theme.css` parser, `@meta` headers, `--phencord-bg-*` incl. `snow`, Billion-Laughs safe `var()` resolver), `color.rs`, `elements/` (incl. `images.rs` load-time pseudo-image validator, `-phencord-effect: snow` / `snowman`, `-phencord-pick`), `fonts.rs` / `fonts/`, `highlight/`, `params.rs`, `read.rs`, `engine/` (`ThemeEngine`, `ManaTheme` semantic table applicator) |
| `crates/phencord-backdrop` | `lib.rs` (UNC/path guards, `supports_wallpaper()`, `is_discord_in_front()`, `prefers_less_motion()`), `card.rs` (2x PNG theme wall card renderer), `host_window.rs` (which window the wallpaper lies behind), `snow.rs` + `{macos,windows}/snow.rs` (falling snow), `wallpaper.rs` (its pixels, read from the file again when a window needs them), `snow_stages.rs` (stages of lying snow, also taken by the installer and ported to `docs/site/snow.js`, `snow_stages/sheet.rs` lays them out in one file), `macos/` (event-driven Metal `CAMetalLayer` backdrop, `AutoreleasePool`, `OwnedId`), `windows/` + `render_cpu.rs` (native Win32 backdrop & CPU renderer), `linux.rs`, `picture.rs` (dimension + allocation-bounded `load_picture` and header-only `check_picture_header`), `oneko/`, `toast/` (theme/wallpaper-skinned `skin.rs`, `canvas.rs`, `win_card.rs`, bottom-right update & holiday cards) |
| `crates/phencord-updater` | `lib.rs` (`UpdateBannerState`, `compute_banner`, `BUILD_CHANNEL`, `BUILD_COMMIT`), `github/` (`UpdateChannel`, `check_release`, `is_update_available`, SHA-256 check), `phoenix/` (Discord CDN manifest fetch, SHA-256-before-decompression, Tar-Slip safe atomic swap), `wasm_bundle/` (manifest & tarball verification), `archive/`, `compat.rs`, `build_stamp.rs` (version, channel and commit inside the library file, read by the installer), `build.rs` + `build_version.rs` (a nightly build gets its version from `PHENCORD_BUILD_VERSION`) |
| `crates/phencord-loader` | Thin `cdylib` entrypoint (`src/lib.rs`, `build.rs`): Unix ctor / Windows `DllMain` + `QueueUserAPC` calling `phencord_host::boot()` |
| `crates/phencord-host` | Host runtime (`rlib`): `bootstrap.rs`, `boot_gate.rs`, `watcher.rs`, `settings/`, `gpui/` (`builder_page.rs` shared page layout, `page_board.rs` Phencord header board with bird, `page_gallery.rs` Themes wall + `Snow` switches, `page_updater.rs`, `modal_window.rs` shared `680 pt` modal shell, `file_img.rs`, `pseudo_snow.rs`, `pseudo_snowman.rs`), `gallery/` (`mod.rs` wall + holiday ordering, `board.rs` `cache/board/` unpacker, `from_picture.rs` OKLab generator, `look.rs`), `holiday.rs` (Dec 15 - Jan 25 prompt), `lying_snow/` (`pile.rs`, `geom.rs`, `state.rs` interactive snow drifts & mouse sweep, `pictures.rs` stages of growth in `cache/snow`, drawn for the pixels of the screen, `snowman.rs` and `state/men.rs` the snowman, `state/memory.rs` which drifts are remembered), `wallpaper.rs`, `native_input/` (incl. `text.rs`, `macos_notify.rs`), `theme_hook/`, `theme_fonts/`, `theme_node/`, `theme_paint/`, `ui_tap/` (incl. `keep_boxes.rs`, `under_panel.rs`, `listen/{snow,snowman}.rs`, `refresh.rs`), `actions/`, `menus/`, `plugin_bus/`, `plugins/` (registry, availability), `rest_intercept/`, `wasm_bridge/`, `wasm_v2_io/`, `rpc_ipc/`, `sidebar_collapse/` (hides the whole channel list column for a plugin, `width` and `end_drag` of Discord's `SidebarResize` are hooked when the first plugin asks), `self_update/` (incl. `scheduler.rs`, `worker.rs`, `platform.rs`, `permissions.rs`, `sign_in.rs`), `open_in_app.rs`, `narrator/`, `spotify.rs`, `system_badge/`, `diagnostics.rs`, `startup_timings.rs`, `win_pipe.rs`, `window_backdrop.rs` |
| `crates/phencord-wasm-host` | Wasmtime Pulley64 host runtime (`engine.rs`, `code_files.rs` with the compiled plugins in `cache/plugin-code`, `breaker.rs`, `limits.rs`, `manifest*.rs`, `bindings*.rs`, `convert*.rs`, `imports*.rs`, `instance*.rs`, `security_v2*.rs`, `host/` with the scan index of `discovery_index.rs`, `session/` (what plugins switched on later have to know, and `redact.rs`, which empties `token` and `*_token` fields of every gateway event), `store_state*.rs`, `mock_backend*.rs`, `test-fixtures/`) |
| `crates/phencord-wasm-build` | Pure-Rust WASM Component builder and manifest packager (`package.rs`, `manifest_extract*.rs`, `manifest_json.rs`, `validate.rs`, `bindings*.rs`, `main.rs`) |
| `crates/phencord-sdk` | Guest & native-testable SDK for WASM plugins (`plugin.rs`, `plugin_v2*.rs`, `context*.rs`, `types*.rs`, `settings.rs`, `helpers.rs`, `mentions.rs` (whom a mention in the chat stands for), `profile.rs` (whose profile is open), `testing/`) |
| `crates/phencord-sdk-abi-v2` | Isolated `wasm32` `wit-bindgen` bindings crate for `phencord:plugin/plugin-v2@0.3.0` |
| `crates/phencord-sdk-macros` | Procedural macros (`#[plugin]`, `#[plugin_v2]`, `#[derive(Settings)]`) |
| `crates/phencord-launcher` | `main.rs` (CLI commands), `platform/` (Phoenix discovery, shadow/APC/LD_PRELOAD launch, uninstall), `apply_update*.rs`, `check*.rs`, `download_phoenix.rs`, `wasm_sync.rs`, `build.rs`, `windows_resources.rs` (icon and version, for `phencord-setup` too) |
| `crates/phencord-installer` | `main.rs` (place of the window, advice where it cannot open), `window.rs` (mouse, keys, focus, frames), `model.rs` (state, changed by what the program tells and by what the person does), `screens/` (words, buttons and picture of every state), `view.rs` + `sheet.rs` + `words.rs` (how they look), `picture/` (the bird strung with one cord, painted by the processor; `motion/` takes every part from wherever it is to where it should be), `work/` (`InFlightGuard`, commands and news, `Computer` as the seam for tests), `actions/` (`mod`, `ops`, `payload`, `wasm_payload`, `target`, `update`, `macos_self_update`, `tests`), `calm.rs` (less motion), `winter.rs` (New Year look, its lying snow is `pile.rs` and `snow_stages.rs` of the other crates), `menu.rs` (menu bar of a Mac), `tests/`, `build.rs` |
| `crates/phencord-setup` | `main.rs` runs `scripts/install-main.ps1` for people who do not want to paste a line into PowerShell. This fork releases it as `PhencordInstaller-windows-x86_64.exe` |
| `crates/phencord-site-bird` | `wasm32-unknown-unknown` `cdylib` (`bird.wasm`) compiling `crates/phencord-installer/src/picture` with a minimal C ABI for `docs/site/bird.js` without touching `phencord-installer` |

### Plugins, Contracts, Assets, Themes & Scripts

| Path | Purpose |
|---|---|
| `wit/` | WIT contracts: `phencord-plugin.wit` (`@0.1.0`), `wit/v2/` (frozen `@0.2.0`), `wit/v3/` (`@0.3.0`) |
| `plugins/wasm/*` | **150** built-in sandboxed WebAssembly Component plugin crates |
| `plugins/embeds/` | Native `FixSpotifyEmbeds` and `BetterYouTubeEmbeds` (`mod.rs`, `script.rs`, `embed.js` for the page Discord plays embeds in, `tests.rs`). The hook is `plugin_bus/embed_script_hook.rs` |
| `plugins/fakenitro/` | Native `FakeNitro` implementation (`mod.rs`, `hooks.rs`, `incoming.rs`, `outgoing.rs`, `state.rs`, `verdict.rs`, `tests*.rs`) |
| `plugins/api.rs` + `plugins/api/` | `NativePlugin` trait, `PluginSpec`, `PluginContext`, typed settings schema, per-plugin JSON store |
| `themes/` | 12 built-in `.theme.css` files, wallpapers (`themes/backgrounds/`), and New Year decorations (`themes/decorations/new-year/`) embedded by `phencord-themes/src/built_in.rs`, plus starter `phencord-glass.theme.css` |
| `assets/` | The icon in two drawings, `phencord.svg` and `phencord-small.svg` (fewer and heavier shapes, up to 40 pixels), and what `scripts/make_icons.py` builds from them (`phencord.ico`, `Phencord.icns`, `phencord.png`, `phencord-128.png`). Retina DMG background (`dmg-background.png`), and `assets/settings/{board,bird,bird-hat}.webp` for the `Phencord` settings board |
| `docs/site/` | The website (`https://phencord.com/`): frame of a page, texts, styles, pictures, `site.js`, `snow.js` (holiday falling + lying snow matching Rust `snow.rs`/`pile.rs`/`snow_stages.rs`, lazy-loaded Dec 15 - Jan 25), and `bird.js` (ES module + `OffscreenCanvas` Worker running `bird.wasm` with static fallback under reduced motion). `scripts/build_site.py` builds it together with `docs/PLUGINS.md`, `docs/ADVANCED.md` and the code of the plugins |
| `scripts/` | `check-file-lines.sh`, `check_file_lines.py`, `check-git-conventions.sh`, `check-phoenix-report.py`, `phoenix_pins.py` (the Discord builds that CI scans, `update` takes the newest Stable), `discord_watch.py` with `discord_watch_issue.py` and `discord_abi.py` (what a new Discord breaks), `package-macos.sh`, `create-dmg.sh`, `dmg-background.html` (the drawing behind `assets/dmg-background.png`), `make_icons.py`, `package-windows.ps1`, `package-linux.sh`, `install.sh`, `install.ps1`, `release_notes.py` (text of a GitHub release), `pr_labels.py` (labels of open pull requests), `check_plugin_docs.py` (`docs/PLUGINS.md` and every "N built-in plugins" match the code), `build_site.py` (`--bird-wasm` optional) with `site_cord.py`, `site_pictures.py`, `site_plugins.py`, `site_themes.py` and `site_markdown.py` (the website), `readme_buttons.py` (a build of the website with the newest release warns when a download button of `README.md` shows another size), plus `test_site_docs.py`, `test_site_themes.py` and `test_snow_js.py` |
| `.github/workflows/` | `ci.yml` (line-limit check + Linux/macOS/Windows tests + strict clippy), `conventions.yml`, `labels.yml` (keeps the labels of open pull requests right, of these only `on hold` is set by hand), `release.yml` (Beta `v0.x.y` releases + WASM bundle), `nightly.yml` (scheduled daily / manual `v0.x.y-nightly.YYYYMMDD.<run>` prereleases from `main`), `discord-watch.yml` (every three hours asks Discord for a Stable build that is newer than `.github/phoenix-pins.json`, scans it for all systems and keeps one issue with the label `discord-update` about the plugins it breaks), `pages.yml` (builds `phencord-site-bird` to `bird.wasm` and publishes the website after a release, only while `SITE_URL` is set). While the repository variable `MAC_RUNNER` is set, the macOS jobs run on the owner's Mac instead of `macos-latest`. Only the DMG is always packed on GitHub, on `macos-26-intel`, because `macos-latest` sometimes has no free machine. `WINDOWS_RUNNER` and `LINUX_RUNNER` do the same for Windows and Linux on the owner's PC, except for arm64 and for the CI of pushes to `main`. A job that may land there needs `timeout-minutes`, third-party actions by full SHA, and has to do without `sudo` |

### Key Architectural Entry Points

| Symbol | Role | Location |
|---|---|---|
| `phencord_host::boot()` | Host runtime entry invoked by thin `phencord-loader` `cdylib` | `crates/phencord-host/src/lib.rs` |
| `WasmPluginHost` / `LivePlugins` | Wasmtime Pulley64 host runtime: discovery and which plugins run / starts and dispatch, shared between threads | `crates/phencord-wasm-host/src/host/` |
| `Plugin` / `PluginV2` | Guest SDK traits for WASM Component plugins | `crates/phencord-sdk/src/{plugin.rs,plugin_v2.rs}` |
| `PluginContext` / `PluginSpec` / `NativePlugin` | Native plugin contract (`FakeNitro`) | `plugins/api.rs` (`plugins/api/`) |
| `Builder` / `Action` / `RawDiv` / `dispatch_action()` | Native GPUI settings page & modal builder (Vencord 1-to-1 UI) | `crates/phencord-host/src/gpui/` |
| `BinaryImage` / `locate_all()` | Mach-O / ELF / PE parser and signature scanner for Discord Phoenix | `crates/phencord-sigscan/src/{image.rs,locate/}` |
| `InlineHook::attach_into` / `attach_sret_into` | Atomic cross-platform ARM64/x86_64 inline detour + `sret` hooker | `crates/phencord-hook/src/lib.rs` |
| `PhencordConfig` / `PhencordPaths` | Atomic `0600` config persistence, sanitization, and OS paths | `crates/phencord-common/src/` |
| `ThemeEngine` | CSS variable resolver and `ManaTheme` live semantic color patcher | `crates/phencord-themes/src/engine/` |
| `check_release` / `is_update_available` | Multi-channel GitHub release resolver (`beta` / `nightly`) | `crates/phencord-updater/src/github/` |

---

## 3. Critical Operational & Safety Invariants (NEVER VIOLATE)

### macOS Keychain / Hot-Swap Rule
- **NEVER re-sign `/Applications/Discord Development.app`** and **NEVER run `phencord install --app "/Applications/Discord Development.app"`** against an already-patched dev install. Re-signing the main app bundle changes its CDHash and triggers a blocking macOS `SecurityAgent` Keychain password prompt.
- A copy that was installed with v0.3.13 or later is called `/Applications/Discord Phoenix.app` and has `Contents/MacOS/Discord` inside. The same rules apply to it.
- **NEVER modify `/Applications/Discord.app` or `~/Library/Application Support/Vencord`.**
- **The regular Discord has the same file names** as our copy since v0.3.13 (`/Applications/Discord.app`, `%LOCALAPPDATA%\Discord\Discord.exe`, and `phoenix-<version>/` folders inside of its own). Phencord never writes into it, closes it or picks it as a target. `patcher::refuse_usual_discord` decides, and our copy is recognized by its folder, never by the name of the program alone.
- To deploy a freshly built `libphencord.dylib` during local macOS testing, hot-swap **only** the dylib and verify `SECURITY_AGENT=false`:

```sh
pkill -f "Discord Development.app/Contents/MacOS/Discord Development" 2>/dev/null || true
sleep 1.2
cp -f target/release/libphencord.dylib "/Applications/Discord Development.app/Contents/MacOS/libphencord.dylib"
codesign --force --sign - "/Applications/Discord Development.app/Contents/MacOS/libphencord.dylib"
open -a "/Applications/Discord Development.app"
sleep 4
echo "SECURITY_AGENT=$(pgrep -x SecurityAgent >/dev/null && echo true || echo false)"
```

### Minimal `unsafe` Policy (Avoid `unsafe` by Default)
- **Do NOT introduce `unsafe` unless strictly unavoidable at a raw FFI / inline-hooking / ABI boundary.** Prefer safe Rust idioms, safe scoped wrappers (such as `gpui::StyleMut`), or vetted safe crates (such as `winreg` on Windows) over hand-rolled `extern` / `objc_msgSend` / `transmute` FFI.
- **NEVER remove or weaken `forbid(unsafe_code)` attributes.** The compiler enforces zero `unsafe` across:
  - Whole crates: `phencord-installer`, `phencord-setup`, `phencord-updater`, `phencord-processes`, `phencord-sdk-macros` (`#![forbid(unsafe_code)]`), `phencord-wasm-build` bin (`#![forbid(unsafe_code)]`), plus `phencord-common` and `phencord-launcher` on non-Windows (`#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]`, with `phencord-common::{backdrop_config,config,exe_hash,health,holiday,local_time,logging,paths,private_file}` forbidden on all platforms), and `phencord-sdk` / `phencord-sdk-abi-v2` / `phencord-site-bird` on non-`wasm32` (`#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]`, `#![deny(unsafe_code)]` everywhere). `phencord-loader`, `phencord-wasm-host`, and `phencord-wasm-build` lib enforce `#![deny(unsafe_code)]`.
  - Pure-safe modules inside FFI crates: `phencord-sigscan` (`build_id`, `sig_cache`, `patcher`, `locate*`, `arch_*`, `func_decode`, `imports`, `index`), `phencord-themes` (`aliases`, `built_in`, `color`, `css`, `elements` incl. `images.rs`, `params`, `read`, `shipped`), `phencord-backdrop` (`card`, `picture`, `render_cpu`, `linux`, `host_window`, `snow`, `snow_stages`, `wallpaper`, `toast/{anim,canvas,layout,skin,style,win_card}`), `phencord-host` (`boot_gate`, `diagnostics`, `holiday`, `lying_snow`, `native_input/text`, `rpc_ipc`, `self_update/{check,phoenix_info,phoenix_swap,phoenix_update,prompt,scheduler,sign_in,swap,swap_wasm,worker}`, `startup_timings`, `wasm_bridge`, `wasm_v2_io`, `watcher`, `theme_paint/backdrop.rs`, `fakenitro/{incoming,outgoing,state}`, and pure-safe GPUI pages, modals, cards, cache, state, and dispatch modules).
- **When `unsafe` is genuinely required** (inline hooks in `phencord-hook`, live image readers in `phencord-sigscan`, low-level GPUI/ObjC/Win32 FFI in `phencord-host`/`phencord-backdrop`, `ManaTheme` writes in `phencord-themes/src/engine/semantic.rs`, `plugins/fakenitro/hooks.rs`, ctor/`DllMain` in `phencord-loader`, mapped plugin code in `phencord-wasm-host/src/code_files.rs`, or Windows COM/APC in `windows_shell`/`launch`): isolate it inside the smallest possible private helper or RAII/scoped wrapper with a safe API, and explain the upheld invariant in a `// SAFETY:` comment.

### FFI, Hook & Memory Safety Invariants
1. **Atomic trampoline publication:** Always install hooks through `InlineHook::attach_into` or `InlineHook::attach_sret_into`, which publishes the trampoline into `&AtomicUsize` (`Ordering::Release`) strictly **before** overwriting target prologue bytes. Never attach first and store the trampoline afterward.
2. **GPUI lifetime & input focus:** Never dereference cached GPUI `*mut Window` / `*mut App` outside guarded callbacks. Always check `settings::is_open()` and `is_window_alive()`, and call `native_input::blur()` whenever Settings closes or tabs switch.
3. **Unaligned & aligned FFI structs:** Keep `write_unaligned` for `StyleRefinement` fields in `gpui/{style,raw_div,builder}.rs`, keep `#[repr(C, align(16))]` (`AlignedCaps`) for `UserCapabilities` copies in `plugins/fakenitro/hooks.rs`, and keep immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
4. **ObjC / Metal lifecycle (`phencord-backdrop`):** Wrap background thread ObjC calls in `AutoreleasePool`, retain/release `CAMetalLayer` and `NSWindow` via `OwnedId`, and verify window membership in `NSApp.windows` before removing child windows.
5. **Lazy zero-overhead plugins:** Disabled plugins (native or WASM) must attach **zero** hooks and perform zero background work. The one exception is what plugins switched on later have to know: the Gateway observer and the hook on incoming messages keep it, and `phencord-wasm-events` works long changes in. Hot message hooks (`on_outgoing_message`, `on_edit_message`, `on_incoming_message`) must never perform synchronous disk I/O (`save_store`/`load_store`). Keep `plugin-data/` excluded from the hot-reload file watcher in `crates/phencord-host/src/watcher.rs`.
6. **WASM plugin locks:** Every plugin has a lock of its own, held for a whole guest call. Take `BRIDGE` before it, never after, and never hold two of them (`host/slot.rs` has the order of the locks inside a plugin). `Session::events()` takes long and has a lock of its own, call it under none of theirs. `HostBackend` methods run under the lock of the calling plugin, so they neither take `BRIDGE` nor call plugins.
7. **`keep_boxes` gate vs window flag:** Without a screen reader running, Discord discards labeled wrapper boxes in `gpui_backend.rs`. Never set the window's screen-reader flag (`Window+0x2941`, or `0x2759` on older Linux arm64) directly: leaving it set slows scrolling ~1.5x, and toggling it around layout breaks first-click channel switches because element IDs shift between frames. Only patch the single gate instruction via `ui_tap/keep_boxes.rs` (verifying live bytes under `ATTACH_LOCK`, deferred to Discord's UI thread on Windows), and never turn it on for wallpaper alone (`WANTED_BACKDROP`).
8. **Theme pseudo-elements & `file_img`:** `#user-panels-card`, `#chat-composer`, and `#rail-home` do not match element rules (wrapper without `Div` or `automation_id`-only); use `#user-panels` / `#user-panels-host`, `#composer-scroller`, `#home` / `#home-face`, and `#workspace > #app-title` (plain `#app-title` hits two `Div`s). Validate `content: url(...)` images strictly once at theme load (`elements/images.rs`), never on the layout thread. `gpui/file_img.rs::address_to_file` must verify all 6 header words before rewriting `img_from_url` handles to `img_file_kind` and trip `UNKNOWN_SHAPE` permanently on mismatch; `prepare_pseudo_file_img` must write the scanner-proven `fill` discriminant explicitly when `object-fit` is omitted because GPUI's `ImageElement` defaults to `Contain`.

### Security Boundaries
- **Installer (`crates/phencord-installer`):** Everything that changes files runs under `InFlightGuard` (`work/mod.rs`, one command at a time) and `lock_for_changes` (`work/worker.rs`, one installer at a time). Keep `validate_phoenix_target` (`actions/target.rs`), and `validate_external_url` (`actions/update.rs`, `https://` only, no `cmd /C start`).
- **Updater & Online Themes:** Enforce `https://`, SSRF IP/localhost blocking, timeouts, `redirects(0)`, bounded response reads, plain release asset filename validation + `resolve_contained`, and SHA-256 verification strictly **before** archive decompression/extraction (`phoenix/`), blocking Tar-Slip symlinks/hardlinks.
- **Sign-in keys:** No plugin may see one. Gateway events pass `without_tokens` (`phencord-wasm-host/src/session/redact.rs`) before they are kept or queued. A new way for Discord's data to reach plugins needs the same check.
- **WASM start-up caches:** `cache/wasm-discovery-index.json` and `cache/plugin-code` only save time. Validate every indexed manifest again, check the SHA-256 at the end of a compiled plugin before it is mapped, keep none of these files open, and before a plugin is enabled check the digest and the embedded manifest of the live file (`read_plugin_for_enable`).
- **Filesystem:** Use canonical symlink-safe `PhencordPaths::resolve_contained`, enforce `0o700` directories and `0o600` private files (config, logs, plugin stores) on Unix, and reject UNC paths in `phencord-backdrop`.
- **Untrusted imports (`apply_settings_json`):** Never allow imported JSON to overwrite `updates.github_repo` or `safe_mode`.

---

## 4. Standard Build, Test & Check Commands

Run these before finishing any change:

```sh
# 0. Format with nightly rustfmt (reads .rustfmt.toml); the check must come back clean
cargo +nightly fmt --all
cargo +nightly fmt --all -- --check

# 1. Source size limits (<= 500 code and <= 2000 test lines per file; blank lines, comments and imports not counted)
./scripts/check-file-lines.sh

# 2. Full workspace unit & integration tests
cargo test --workspace
cargo test -p phencord-sigscan --features all-targets

# 3. Strict lint (must be 0 warnings)
cargo clippy --workspace --all-targets -- -D warnings

# 4. Cross-architecture macOS Intel check
cargo check --target x86_64-apple-darwin --workspace

# 5. Release build + live Discord Phoenix signature verification
cargo build --release --workspace
./target/release/phencord check   # add --app <path> for a Discord in another place

# 6. Verify embedded standalone installer cfg compiles cleanly
PHENCORD_EMBED_LOADER_PATH="$PWD/target/release/libphencord.dylib" \
PHENCORD_EMBED_LAUNCHER_PATH="$PWD/target/release/phencord" \
  cargo clippy -p phencord-installer --all-targets -- -D warnings
```

After a new version of `gpui` open the installer on macOS, Windows and Linux: its tests run without a screen.

---

## 5. Packaging & Release Channels

- **macOS:** `./scripts/package-macos.sh` builds `dist/Phencord Installer.app` (ad-hoc signed) and styled Retina `dist/PhencordInstaller-macos-universal.dmg` via `scripts/create-dmg.sh` and `assets/dmg-background.png` (drawn by `scripts/dmg-background.html`, which says how to make the picture).
- **Windows:** `./scripts/package-windows.ps1` builds loader + launcher, embeds both plus `assets/phencord.ico` (with `windows_subsystem = "windows"`, no console window) into standalone `dist/PhencordInstaller-windows-<arch>.exe`, plus `dist/phencord-windows-<arch>.zip`.
- **Linux:** `./scripts/package-linux.sh` builds standalone `dist/PhencordInstaller-linux-<arch>` plus `dist/phencord-linux-<arch>.tar.gz`.
- **Release channels:**
  - `beta` — versioned `v0.x.y` releases via `.github/workflows/release.yml` (`make_latest: true`, default channel; never notifies or updates to Nightly).
  - `nightly` — versioned `v0.x.y-nightly.YYYYMMDD.<run>` prereleases built daily at `03:00 UTC` (when `main` has new changes) or manually via `.github/workflows/nightly.yml` (`prerelease: true`, `make_latest: false`).
  - Users can switch channels in Discord Settings (`Phencord Settings > Updater > Release Channel`), via `phencord update --channel <beta|nightly>`, or via `PHENCORD_CHANNEL` in `scripts/install.sh` / `scripts/install.ps1`.

---

## 6. Code Style & UI Conventions

- **Formatting:** Rust follows the nightly rustfmt settings pinned in `.rustfmt.toml` (Sunbird's style: 3-space indent, width 100, aligned struct fields and enum discriminants, `StdExternalCrate` import groups, one import per line, wrapped comments; `unstable_features = true`), and `.editorconfig` carries the same indent for editors. Format with `cargo +nightly fmt --all` until `cargo +nightly fmt --all -- --check` is clean (chained closures can take a second pass). Never run stable `rustfmt` or stable `cargo fmt`, which ignore the unstable options and reformat every file. Keep `format_strings` off: nightly rustfmt splits string literals with `\"` escapes into invalid code. Start a doc heading such as `/// # Safety` after a blank `///` line, or `wrap_comments` merges it into the paragraph above.
- **Source size limits (non-negotiable):** Every source code file in `crates/`, `plugins/`, and `scripts/` (`*.rs`, `*.html`, `*.css`, `*.js`, `*.sh`, `*.ps1`, `*.m`, `*.py`) holds **at most 500 lines of code and at most 2000 lines of tests**. Only content lines count: blank lines, comments, and imports (`use`, `extern crate`, `mod x;` declarations with their attributes, and each language's import lines) are not counted. Test code is a test file (`tests.rs`, `tests_*.rs`, `*_tests.rs`, `*_test.rs`, `test_*.rs`, `*fixture*.rs`, files under `tests/`, or a file declared by a `#[cfg(test)] mod x;`) plus every item behind `#[test]` or a test-only `#[cfg(test)]` / `#[cfg(all(test, ...))]` in other files. Split into cohesive submodules before a file passes either limit. Verify before finishing any change with `./scripts/check-file-lines.sh` (also enforced in CI).
- All in-Discord UI copy, settings labels, and tooltips are **English** and match Vencord's layout, spacing, and native Discord GPUI components 1-to-1. Do not alter card geometry, padding, or modal layout unless explicitly requested.
- Keep cross-platform `#[cfg(...)]` code warning-free under `cargo clippy --workspace --all-targets -- -D warnings` on Linux, macOS, and Windows (gate macOS-only helpers/imports/tests properly).
- When bumping signature scanner structs or offsets in `crates/phencord-sigscan`, increment `SCAN_SCHEMA_VERSION` so stale user caches invalidate cleanly.
- Discord shows no window until `locate_all()` ends. A new search asks `crate::index` (`find_callers`, `code_refs`, `data_pointers`, `relocated_pointers`, `location_slots_by_suffix`) instead of walking `img.text` or `img.data` once more, and a walk the index cannot replace goes through `index::split_work`.
- Every new security boundary, parser hardening, or plugin pipeline change should include focused unit tests.
- Keep `git` commits clean and explicit; never commit `target/`, `dist/`, `.DS_Store`, or local logs.
- Follow **Conventional Commits** (`<type>(<optional-scope>): <description>`, e.g. `feat(sigscan): ...`, `fix(installer): ...`, `ci: ...`) for all commit messages and PR titles, and use `<type>/<short-kebab-description>` for branch names (e.g. `feat/windows-pe-patcher`, `fix/macos-gatekeeper`). Enable local hooks once with `git config core.hooksPath .githooks`; CI enforces both rules via `.github/workflows/conventions.yml` and `scripts/check-git-conventions.sh`.
- Before opening or merging a PR, follow `.github/PULL_REQUEST_TEMPLATE.md` (`Problem`, `Change`, `Three bug questions` and `Prevention` for bug fixes, concrete `Verification`) and run an in-house code review against [REVIEW.md](./REVIEW.md) instead of external bots like CodeRabbit, posting the structured **Code Review Summary** comment and any line-anchored inline comments directly onto the GitHub PR via `gh`.
- **Merging:** Everything goes into `main`. There is no development branch. Merge our own PRs with a merge commit, because `scripts/release_notes.py` lists every commit of theirs, and PRs from forks with a squash, so that the list gets one line with the title of the PR. An unfinished PR waits with the label `on hold`.
- **PRs from outside:** Read the whole diff before you allow its workflows to run or build any of it. Without the maintainer's word never allow them, push to the author's branch, or merge.

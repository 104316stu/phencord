# Phencord — Agent & Developer Guide

Phencord is a cross-platform (`macOS arm64 + x86_64`, `Windows x86_64 + arm64`, `Linux x86_64 + arm64`) native Rust mod loader for **Discord Phoenix** (currently shipped on the `Discord Development` channel). It injects a thin native library (`libphencord.dylib` / `phencord.dll` / `libphencord.so`) into the GPUI-based Discord binary, delegates runtime logic to `phencord-host`, renders native Vencord-style Settings tabs directly inside Discord's GPUI tree, runs **145 working built-in plugins** (native `FakeNitro`, `FixSpotifyEmbeds`, and `BetterYouTubeEmbeds` plus **142** sandboxed WebAssembly Component plugins via Wasmtime/Pulley64), applies `.theme.css` themes onto `ManaTheme`, and renders a zero-idle native wallpaper backdrop (Metal on macOS, Win32 on Windows).

> `CLAUDE.md` and `GEMINI.md` are symlinks to this file. Keep all repository-wide instructions here so every AI agent reads the exact same source of truth.

---

## 1. Architecture & Core Flows

### Crate Dependency Overview

```text
phencord-installer (GUI WebView installer, embeds loader + launcher + WASM bundle in release)
phencord-launcher  (CLI: check | run | safe | init | install | uninstall | update | apply-update | download-phoenix)
  ├── phencord-common     (paths, atomic config, rotating 0600 logs, health registry)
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
        ├── plugins/fakenitro/  (native FakeNitro plugin compiled into phencord-host)
        ├── plugins/embeds/     (native FixSpotifyEmbeds and BetterYouTubeEmbeds, compiled into phencord-host)
        └── plugins/catalog/    (16 non-Native declarative catalog entries + 1 hidden marker)

WASM plugin toolchain & SDK:
  phencord-wasm-build  (builds plugins/wasm/* into WebAssembly Components + plugins-manifest.json)
  phencord-sdk         (guest & native-testable SDK for WASM plugins)
  phencord-sdk-abi-v2  (isolated wasm32 wit-bindgen bindings for phencord:plugin/plugin-v2@0.3.0)
  phencord-sdk-macros  (#[plugin], #[plugin_v2], #[derive(Settings)] proc-macros)
  wit/                 (WIT contracts: phencord-plugin.wit, wit/v2/, wit/v3/)
  plugins/wasm/*       (142 sandboxed WebAssembly Component plugin crates)
```

### Runtime Lifecycle Inside Discord Phoenix

1. **Injection & Bootstrap (`crates/phencord-loader/src/lib.rs` -> `crates/phencord-host/src/bootstrap.rs`):**
   - `phencord-loader` is a thin `cdylib` (`__mod_init_func` / `.init_array` on Unix, `DllMain` + `QueueUserAPC` and `phencord_entry` on Windows) that calls `phencord_host::boot()`.
   - `phencord_host::boot()` runs `bootstrap_entry()` synchronously on Discord's main thread during process start-up: it loads `PhencordConfig` (`phencord-common`), verifies safe-mode flag, initializes rotating `0600` logging, and opens a live image view of the running Discord Phoenix binary (`BinaryImage::current_process()`), without the function and relocation tables only a scan needs.
   - Runs signature scan (or loads the cached report named after `sig_cache_key()` and gated by `SCAN_SCHEMA_VERSION`) to locate GPUI widget constructors, User Settings sidebar/content/overlay hooks, `ManaTheme` color table, message/voice/capability functions, plugin hooks, actions, menus, and icon tables, installs the Settings and `ManaTheme` hooks, chooses the enabled WASM plugins and attaches the hooks they need (`wasm_bridge::choose_for_boot()`), then spawns the `phencord-bootstrap` thread for deferred UI/runtime startup (native input, themes, backdrop, file watcher, cleanup after updates, executable SHA-256, update check). Keep heavy work out of the synchronous phase: Discord's `main()` waits for it, and the `startup_timings` line in the log shows how long.
2. **Native GPUI Settings UI (`crates/phencord-host/src/{settings,gpui,native_input}/`):**
   - `settings/` hooks Discord's User Settings sidebar builder, settings page router, and outer overlay renderer. It caches live `*mut Window` / `*mut App` pointers only while Settings is open and validates window liveness (`is_window_alive()`) before every UI refresh.
   - `gpui/` builds native GPUI `RawDiv` / `Builder` / `Action` trees matching Vencord's 1-to-1 layout (`Phencord`, `Plugins`, `Themes`, `Updater`, `Backup & Restore`, plus modal plugin settings popups for native and WASM plugins rendered over the dimmed Settings overlay).
   - `native_input/` captures OS keyboard input (macOS `NSEvent` monitor / Win32 hooks) strictly while an input field inside Phencord Settings is focused, enforces UTF-8 length caps, and blurs automatically when Settings closes or tabs switch.
3. **Lazy Plugin System (`plugins/{api,fakenitro,catalog,wasm}/` + `crates/phencord-host/src/{plugin_bus,plugins,wasm_bridge,wasm_v2_io}/` + `phencord-wasm-host`):**
   - **145 working built-in plugins**: native `FakeNitro`, `FixSpotifyEmbeds`, and `BetterYouTubeEmbeds` plus **142** sandboxed WebAssembly Component plugins under `plugins/wasm/*` executed via Wasmtime/Pulley64 in `phencord-wasm-host` (supports `@0.1.0`, frozen `@0.2.0`, and `@0.3.0` WIT ABIs). Users can also drop in custom WASM plugins.
   - `plugins/catalog/` holds the **16** non-Native declarative catalog entries (`12` `UnsupportedOnPhoenix`, `4` `BuiltIntoDiscord`, `0` `NotYetWorking`) plus `1` hidden `noMiddleClickPaste` marker; zero stubs are instantiated at runtime.
   - `plugin_bus/` and `wasm_bridge/` dispatch events only to **enabled** plugins. Disabled plugins attach zero hooks and perform zero background work.
   - A plugin switched on later needs no restart: the Gateway observer is attached even while all plugins are off, and `phencord-wasm-host/src/session/` keeps the `READY` and `READY_SUPPLEMENTAL` of every signed-in account. (Not without plugin files, not in Safe Mode, and not on Linux, where the scanner does not find the observer.) A plugin that starts gets both brought up to date (`Session::events()`), before anything else in its inbox. The changes themselves are never sent again, because plugins answer some of them with a notice or a request. Longer than 400 KB, `READY` reaches plugins as Discord itself splits it, with a `GUILD_CREATE` per server (`session/parts.rs`). A hook call does not wait until its plugin has read all of these, only for the server its message is from.
   - Discord keeps its finished lists (channels, members, friends) in a worker and looks at them again only after a change in the client or once a minute. A hook that changes what such a list is built from has to make the worker build it anew, see `plugin_bus/hidden_channels_hooks.rs` and `actions/lists.rs`.
   - Set `requires_restart` on a plugin or a setting only if it really works only after a restart: a change then raises the amber `Restart required!` banner (`wasm_bridge/restart.rs`).
   - WASM plugins start off Discord's threads: `phencord-wasm-worker` compiles and starts the chosen ones (`LivePlugins::start_chosen()`), those that hide something from other people first. Until such a plugin runs, typing, activities and the badge stay hidden (`awaits_plugin_with()`).
   - What a plugin gets without a verdict goes through its inbox (`host/inbox.rs`), also from before its start: gateway events, REST answers Discord got, and answers to its own requests. `phencord-wasm-events` hands them over, and a hook call brings its plugin up to date first. A frame (`on_ui`, `on_ui_text`) does not wait for a plugin with a long message: it repeats the last answer for the same element, and one more frame follows. On Linux nobody can ask Discord for a frame, so there new data shows with the next one Discord draws.
   - `plugins/fakenitro/` (`hooks.rs` + safe `incoming.rs`/`outgoing.rs`/`state.rs`/`verdict.rs`) hooks `UserCapabilities` (using `#[repr(C, align(16))]` `AlignedCaps`), emoji/sticker sending, Nitro themes, and streaming quality gates.
4. **Live Themes & Native Backdrop (`crates/phencord-host/src/{theme_hook,theme_fonts,theme_node,theme_paint,watcher.rs}` + `phencord-themes` + `phencord-backdrop`):**
   - `phencord-themes` parses Vencord/BetterDiscord `.theme.css` files with cycle/DAG Billion-Laughs protection (`MAX_RESOLVED_LEN`), computes semantic colors, and patches Discord's `ManaTheme` table via immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
   - `phencord-backdrop/src/macos/` attaches an event-driven `CAMetalLayer` child window behind Discord's transparent window with zero idle redraws (with Win32 backdrop/toast in `windows/` + `render_cpu.rs`); `picture.rs` guards image decoding against decompression bombs; `toast/` renders the bottom-right update toast; `oneko/` renders the optional companion sprite.
   - Hot-reload file watcher in `crates/phencord-host/src/watcher.rs` watches config/themes while explicitly excluding `plugin-data/`.
5. **Installer, Patcher & Updater (`phencord-installer` + `phencord-launcher` + `phencord-sigscan/src/patcher/` + `phencord-updater`):**
   - `patcher/` performs reversible binary patching: Mach-O `LC_LOAD_DYLIB @executable_path/libphencord.dylib` injection + ad-hoc signing on macOS, `LD_PRELOAD` wrapper + `.phencord-orig` backup on Linux, and PE import/side-by-side DLL placement on Windows.
   - `phencord-installer` renders Vencord-style GUI via `tao` + `wry` (`installer.{html,css,js}` + `main.rs` + `ipc.rs` + `macos_menu.rs` + `actions/`), supports self-contained embedded loader/launcher (`cfg(phencord_embedded_payload)`) and WASM bundle (`cfg(phencord_embedded_wasm_plugins)`), and downloads/verifies official Discord Phoenix `full.distro` archives via `phencord-updater/src/phoenix/`.
   - `phencord-updater` resolves GitHub Releases across `beta` (`v0.x.y`) and `nightly` (`v0.x.y-nightly.YYYYMMDD.<run>`) channels with SemVer 2.0.0 ordering and SHA-256 verification (`github/`), manages verified WASM plugin bundles (`wasm_bundle/`), and handles Phoenix downloads (`phoenix/`).

---

## 2. Workspace & Module Map

### Crates

| Path | Key Files & Responsibilities |
|---|---|
| `crates/phencord-common` | `paths.rs` (`PhencordPaths`, symlink-safe `resolve_contained`), `config.rs` (`PhencordConfig`, `UpdateConfig`, sanitization, atomic `0600` save), `logging.rs` (rotating `0600` logger), `health.rs` (subsystem status registry), `private_file.rs` (atomic `0600` cache files, `FileStamp`), `exe_hash.rs` (`stat`-cached executable SHA-256), `local_time.rs`, `windows_shell.rs` |
| `crates/phencord-hook` | `lib.rs` (`InlineHook::attach_into`, `attach_sret_into`, atomic trampoline publication), `arm64.rs` (ARM64 instruction relocation & trampoline builder), `x64.rs` (`iced-x86` decoder/relocator), `slot.rs`, `memory/` (W^X page protection, thread parking, icache flush) |
| `crates/phencord-sigscan` | `lib.rs`, `image.rs` (`BinaryImage`), `build_id.rs` (linker build id, `sig_cache_key()`), `sig_cache.rs` (signature cache files, pre-warmed by the installer and `phencord check`), `macho.rs`, `elf.rs`, `pe.rs`, `imports.rs`, `arch_arm64.rs`, `arch_x64.rs`, `func_decode/`, `locate/` (`locate_all()`, `SCAN_SCHEMA_VERSION`), `locate_settings/`, `locate_gpui/`, `locate_fakenitro/`, `locate_plugins/`, `locate_actions/`, `locate_menus/`, `patcher/` (reversible OS patching) |
| `crates/phencord-themes` | `aliases.rs`, `css/` (`.theme.css` parser, `@meta` headers, Billion-Laughs safe `var()` resolver), `color.rs`, `elements/`, `fonts.rs` / `fonts/`, `highlight/`, `params.rs`, `read.rs`, `engine/` (`ThemeEngine`, `ManaTheme` semantic table applicator) |
| `crates/phencord-backdrop` | `lib.rs` (UNC/path guards), `macos/` (event-driven Metal `CAMetalLayer` backdrop, `AutoreleasePool`, `OwnedId`), `windows/` + `render_cpu.rs` (native Win32 backdrop & CPU renderer), `linux.rs`, `picture.rs` (dimension + allocation-bounded image decoder), `oneko/`, `toast/` (native bottom-right update toast) |
| `crates/phencord-updater` | `lib.rs` (`UpdateBannerState`, `compute_banner`, `BUILD_CHANNEL`, `BUILD_COMMIT`), `github/` (`UpdateChannel`, `check_release`, `is_update_available`, SHA-256 check), `phoenix/` (Discord CDN manifest fetch, SHA-256-before-decompression, Tar-Slip safe atomic swap), `wasm_bundle/` (manifest & tarball verification), `archive/`, `compat.rs`, `build.rs` |
| `crates/phencord-loader` | Thin `cdylib` entrypoint (`src/lib.rs`, `build.rs`): Unix ctor / Windows `DllMain` + `QueueUserAPC` calling `phencord_host::boot()` |
| `crates/phencord-host` | Host runtime (`rlib`): `bootstrap.rs`, `boot_gate.rs`, `watcher.rs`, `settings/`, `gpui/` (Vencord 1-to-1 Settings UI & modals), `native_input/`, `theme_hook/`, `theme_fonts/`, `theme_node/`, `theme_paint/`, `ui_tap/`, `actions/`, `menus/`, `plugin_bus/`, `plugins/` (registry, availability, catalog), `rest_intercept/`, `wasm_bridge/`, `wasm_v2_io/`, `rpc_ipc/`, `self_update/`, `open_in_app.rs`, `narrator/`, `spotify.rs`, `system_badge/`, `diagnostics.rs`, `startup_timings.rs`, `win_pipe.rs` |
| `crates/phencord-wasm-host` | Wasmtime Pulley64 host runtime (`engine.rs` with the compile cache in `cache/wasmtime`, `breaker.rs`, `limits.rs`, `manifest*.rs`, `bindings*.rs`, `convert*.rs`, `imports*.rs`, `instance*.rs`, `security_v2*.rs`, `host/` with the scan index of `discovery_index.rs`, `session/` (what plugins switched on later have to know), `store_state*.rs`, `mock_backend*.rs`, `test-fixtures/`) |
| `crates/phencord-wasm-build` | Pure-Rust WASM Component builder and manifest packager (`package.rs`, `manifest_extract*.rs`, `manifest_json.rs`, `validate.rs`, `bindings*.rs`, `main.rs`) |
| `crates/phencord-sdk` | Guest & native-testable SDK for WASM plugins (`plugin.rs`, `plugin_v2*.rs`, `context*.rs`, `types*.rs`, `settings.rs`, `helpers.rs`, `testing/`) |
| `crates/phencord-sdk-abi-v2` | Isolated `wasm32` `wit-bindgen` bindings crate for `phencord:plugin/plugin-v2@0.3.0` |
| `crates/phencord-sdk-macros` | Procedural macros (`#[plugin]`, `#[plugin_v2]`, `#[derive(Settings)]`) |
| `crates/phencord-launcher` | `main.rs` (CLI commands), `platform/` (Phoenix discovery, shadow/APC/LD_PRELOAD launch, uninstall), `apply_update*.rs`, `check*.rs`, `download_phoenix.rs`, `wasm_sync.rs`, `build.rs` |
| `crates/phencord-installer` | `main.rs` (`tao` + `wry` window, strict CSP, navigation & `NewWindowResponse::Deny` guards), `ipc.rs` (`InFlightGuard`, IPC router), `macos_menu.rs` (`muda`), `installer.{html,css,js}` (DOM-only UI, zero `innerHTML`), `actions/` (`mod`, `ops`, `payload`, `wasm_payload`, `target`, `update`, `macos_self_update`, `tests`), `tests.rs`, `build.rs` |

### Plugins, Contracts, Assets, Themes & Scripts

| Path | Purpose |
|---|---|
| `wit/` | WIT contracts: `phencord-plugin.wit` (`@0.1.0`), `wit/v2/` (frozen `@0.2.0`), `wit/v3/` (`@0.3.0`) |
| `plugins/wasm/*` | **142** built-in sandboxed WebAssembly Component plugin crates |
| `plugins/embeds/` | Native `FixSpotifyEmbeds` and `BetterYouTubeEmbeds` (`mod.rs`, `script.rs`, `embed.js` for the page Discord plays embeds in, `tests.rs`). The hook is `plugin_bus/embed_script_hook.rs` |
| `plugins/fakenitro/` | Native `FakeNitro` implementation (`mod.rs`, `hooks.rs`, `incoming.rs`, `outgoing.rs`, `state.rs`, `verdict.rs`, `tests*.rs`) |
| `plugins/catalog/` | **16** non-Native declarative catalog entries (`12` `UnsupportedOnPhoenix`, `4` `BuiltIntoDiscord`, `0` `NotYetWorking`) plus `1` hidden `noMiddleClickPaste` marker |
| `plugins/api.rs` + `plugins/api/` | `NativePlugin` trait, `PluginSpec`, `PluginContext`, typed settings schema, per-plugin JSON store |
| `themes/` | Built-in starter `.theme.css` theme (`phencord-glass.theme.css`) |
| `assets/` | App icons (`phencord.svg` vector source, `Phencord.icns`, `phencord.ico`, `phencord.png`, `phencord-128.png`) and Retina DMG background (`dmg-background.png`) |
| `scripts/` | `check-file-lines.sh`, `check_file_lines.py`, `check-git-conventions.sh`, `check-phoenix-report.py`, `package-macos.sh`, `create-dmg.sh`, `gen-dmg-background.m`, `package-windows.ps1`, `package-linux.sh`, `install.sh`, `install.ps1` |
| `.github/workflows/` | `ci.yml` (line-limit check + Linux/macOS/Windows tests + strict clippy), `conventions.yml`, `release.yml` (Beta `v0.x.y` releases + WASM bundle), `nightly.yml` (scheduled daily / manual `v0.x.y-nightly.YYYYMMDD.<run>` prereleases from `main`). While the repository variable `MAC_RUNNER` is set, the macOS jobs run on the owner's Mac instead of `macos-latest`. `WINDOWS_RUNNER` and `LINUX_RUNNER` do the same for Windows and Linux on the owner's PC, except for arm64 and for the CI of pushes to `main`. A job that may land there needs `timeout-minutes`, third-party actions by full SHA, and has to do without `sudo` |

### Key Architectural Entry Points

| Symbol | Role | Location |
|---|---|---|
| `phencord_host::boot()` | Host runtime entry invoked by thin `phencord-loader` `cdylib` | `crates/phencord-host/src/lib.rs` |
| `WasmPluginHost` / `LivePlugins` | Wasmtime Pulley64 host runtime: discovery and which plugins run / starts and dispatch, shared between threads | `crates/phencord-wasm-host/src/host/` |
| `Plugin` / `PluginV2` | Guest SDK traits for WASM Component plugins | `crates/phencord-sdk/src/{plugin.rs,plugin_v2.rs}` |
| `PluginContext` / `PluginSpec` / `NativePlugin` | Native plugin contract (`FakeNitro` + catalog metadata) | `plugins/api.rs` (`plugins/api/`) |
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
- **NEVER modify `/Applications/Discord.app` or `~/Library/Application Support/Vencord`.**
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
- **Do NOT introduce `unsafe` unless strictly unavoidable at a raw FFI / inline-hooking / ABI boundary.** Prefer safe Rust idioms, safe scoped wrappers (such as `gpui::StyleMut`), or vetted safe crates (such as `muda` on macOS and `winreg` on Windows) over hand-rolled `extern` / `objc_msgSend` / `transmute` FFI.
- **NEVER remove or weaken `forbid(unsafe_code)` attributes.** The compiler enforces zero `unsafe` across:
  - Whole crates: `phencord-installer`, `phencord-updater`, `phencord-sdk-macros` (`#![forbid(unsafe_code)]`), `phencord-wasm-build` bin (`#![forbid(unsafe_code)]`), plus `phencord-common` and `phencord-launcher` on non-Windows (`#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]`, with `phencord-common::{config,exe_hash,health,local_time,logging,paths,private_file}` forbidden on all platforms), and `phencord-sdk` / `phencord-sdk-abi-v2` on non-`wasm32` (`#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]`, `#![deny(unsafe_code)]` everywhere). `phencord-loader`, `phencord-wasm-host`, and `phencord-wasm-build` lib enforce `#![deny(unsafe_code)]`.
  - Pure-safe modules inside FFI crates: `phencord-sigscan` (`build_id`, `sig_cache`, `patcher`, `locate*`, `arch_*`, `func_decode`, `imports`), `phencord-themes` (`aliases`, `color`, `css`, `elements`, `params`, `read`), `phencord-backdrop` (`picture`, `render_cpu`, `linux`), `phencord-host` (`boot_gate`, `diagnostics`, `rpc_ipc`, `startup_timings`, `wasm_bridge`, `wasm_v2_io`, `watcher`, `plugins/catalog.rs`, `fakenitro/{incoming,outgoing,state}`, and pure-safe GPUI pages, modals, cards, cache, state, and dispatch modules).
- **When `unsafe` is genuinely required** (inline hooks in `phencord-hook`, live image readers in `phencord-sigscan`, low-level GPUI/ObjC/Win32 FFI in `phencord-host`/`phencord-backdrop`, `ManaTheme` writes in `phencord-themes/src/engine/semantic.rs`, `plugins/fakenitro/hooks.rs`, ctor/`DllMain` in `phencord-loader`, or Windows COM/APC in `windows_shell`/`launch`): isolate it inside the smallest possible private helper or RAII/scoped wrapper with a safe API, and explain the upheld invariant in a `// SAFETY:` comment.

### FFI, Hook & Memory Safety Invariants
1. **Atomic trampoline publication:** Always install hooks through `InlineHook::attach_into` or `InlineHook::attach_sret_into`, which publishes the trampoline into `&AtomicUsize` (`Ordering::Release`) strictly **before** overwriting target prologue bytes. Never attach first and store the trampoline afterward.
2. **GPUI lifetime & input focus:** Never dereference cached GPUI `*mut Window` / `*mut App` outside guarded callbacks. Always check `settings::is_open()` and `is_window_alive()`, and call `native_input::blur()` whenever Settings closes or tabs switch.
3. **Unaligned & aligned FFI structs:** Keep `write_unaligned` for `StyleRefinement` fields in `gpui/{style,raw_div,builder}.rs`, keep `#[repr(C, align(16))]` (`AlignedCaps`) for `UserCapabilities` copies in `plugins/fakenitro/hooks.rs`, and keep immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
4. **ObjC / Metal lifecycle (`phencord-backdrop`):** Wrap background thread ObjC calls in `AutoreleasePool`, retain/release `CAMetalLayer` and `NSWindow` via `OwnedId`, and verify window membership in `NSApp.windows` before removing child windows.
5. **Lazy zero-overhead plugins:** Disabled plugins (native or WASM) must attach **zero** hooks and perform zero background work. The one exception is what plugins switched on later have to know: the Gateway observer keeps it, and `phencord-wasm-events` works long changes in. Hot message hooks (`on_outgoing_message`, `on_edit_message`, `on_incoming_message`) must never perform synchronous disk I/O (`save_store`/`load_store`). Keep `plugin-data/` excluded from the hot-reload file watcher in `crates/phencord-host/src/watcher.rs`.
6. **WASM plugin locks:** Every plugin has a lock of its own, held for a whole guest call. Take `BRIDGE` before it, never after, and never hold two of them (`host/slot.rs` has the order of the locks inside a plugin). `Session::events()` takes long and has a lock of its own, call it under none of theirs. `HostBackend` methods run under the lock of the calling plugin, so they neither take `BRIDGE` nor call plugins.

### Security Boundaries
- **Installer WebView (`crates/phencord-installer`):** Zero `innerHTML` in `installer.html` and `installer.js` (use DOM `createElement`/`textContent`/`replaceChildren`), keep strict CSP, `with_navigation_handler`, `with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)`, `InFlightGuard` (`ipc.rs`), `validate_phoenix_target` (`actions/target.rs`), and `validate_external_url` (`actions/update.rs`, `https://` only, no `cmd /C start`).
- **Updater & Online Themes:** Enforce `https://`, SSRF IP/localhost blocking, timeouts, `redirects(0)`, bounded response reads, plain release asset filename validation + `resolve_contained`, and SHA-256 verification strictly **before** archive decompression/extraction (`phoenix/`), blocking Tar-Slip symlinks/hardlinks.
- **WASM start-up caches:** `cache/wasm-discovery-index.json` and `cache/wasmtime` only save time. Validate every indexed manifest again, and before a plugin is enabled check the digest and the embedded manifest of the live file (`read_plugin_for_enable`).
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
./target/release/phencord check --app "/Applications/Discord Development.app"

# 6. Verify embedded standalone installer cfg compiles cleanly
PHENCORD_EMBED_LOADER_PATH="$PWD/target/release/libphencord.dylib" \
PHENCORD_EMBED_LAUNCHER_PATH="$PWD/target/release/phencord" \
  cargo clippy -p phencord-installer --all-targets -- -D warnings
```

Note on Cargo output: upstream `block v0.1.6` (pulled transitively on macOS) emits a known future-incompat warning; do not bump `tao`/`wry` major versions casually without re-testing WebView IPC on macOS/Windows/Linux.

---

## 5. Packaging & Release Channels

- **macOS:** `./scripts/package-macos.sh` builds `dist/Phencord Installer.app` (ad-hoc signed) and styled Retina `dist/PhencordInstaller-macos-universal.dmg` via `scripts/create-dmg.sh` and `assets/dmg-background.png` (regenerate artwork with `scripts/gen-dmg-background.m`).
- **Windows:** `./scripts/package-windows.ps1` builds loader + launcher, embeds both plus `assets/phencord.ico` (with `windows_subsystem = "windows"`, no console window) into standalone `dist/PhencordInstaller-windows-<arch>.exe`, plus `dist/phencord-windows-<arch>.zip`.
- **Linux:** `./scripts/package-linux.sh` builds standalone `dist/PhencordInstaller-linux-<arch>` plus `dist/phencord-linux-<arch>.tar.gz`.
- **Release channels:**
  - `beta` — versioned `v0.x.y` releases via `.github/workflows/release.yml` (`make_latest: true`, default channel; never notifies or updates to Nightly).
  - `nightly` — versioned `v0.x.y-nightly.YYYYMMDD.<run>` prereleases built daily at `03:00 UTC` (when `main` has new changes) or manually via `.github/workflows/nightly.yml` (`prerelease: true`, `make_latest: false`).
  - Users can switch channels in Discord Settings (`Phencord > Updater > Release Channel`), via `phencord update --channel <beta|nightly>`, or via `PHENCORD_CHANNEL` in `scripts/install.sh` / `scripts/install.ps1`.

---

## 6. Code Style & UI Conventions

- **Formatting:** Rust follows the nightly rustfmt settings pinned in `.rustfmt.toml` (Sunbird's style: 3-space indent, width 100, aligned struct fields and enum discriminants, `StdExternalCrate` import groups, one import per line, wrapped comments; `unstable_features = true`), and `.editorconfig` carries the same indent for editors. Format with `cargo +nightly fmt --all` until `cargo +nightly fmt --all -- --check` is clean (chained closures can take a second pass). Never run stable `rustfmt` or stable `cargo fmt`, which ignore the unstable options and reformat every file. Keep `format_strings` off: nightly rustfmt splits string literals with `\"` escapes into invalid code. Start a doc heading such as `/// # Safety` after a blank `///` line, or `wrap_comments` merges it into the paragraph above.
- **Source size limits (non-negotiable):** Every source code file in `crates/`, `plugins/`, and `scripts/` (`*.rs`, `*.html`, `*.css`, `*.js`, `*.sh`, `*.ps1`, `*.m`, `*.py`) holds **at most 500 lines of code and at most 2000 lines of tests**. Only content lines count: blank lines, comments, and imports (`use`, `extern crate`, `mod x;` declarations with their attributes, and each language's import lines) are not counted. Test code is a test file (`tests.rs`, `tests_*.rs`, `*_tests.rs`, `*_test.rs`, `test_*.rs`, `*fixture*.rs`, files under `tests/`, or a file declared by a `#[cfg(test)] mod x;`) plus every item behind `#[test]` or a test-only `#[cfg(test)]` / `#[cfg(all(test, ...))]` in other files. Split into cohesive submodules before a file passes either limit. Verify before finishing any change with `./scripts/check-file-lines.sh` (also enforced in CI).
- All in-Discord UI copy, settings labels, and tooltips are **English** and match Vencord's layout, spacing, and native Discord GPUI components 1-to-1. Do not alter card geometry, padding, or modal layout unless explicitly requested.
- Keep cross-platform `#[cfg(...)]` code warning-free under `cargo clippy --workspace --all-targets -- -D warnings` on Linux, macOS, and Windows (gate macOS-only helpers/imports/tests properly).
- When bumping signature scanner structs or offsets in `crates/phencord-sigscan`, increment `SCAN_SCHEMA_VERSION` so stale user caches invalidate cleanly.
- Every new security boundary, parser hardening, or plugin pipeline change should include focused unit tests.
- Keep `git` commits clean and explicit; never commit `target/`, `dist/`, `.DS_Store`, or local logs.
- Follow **Conventional Commits** (`<type>(<optional-scope>): <description>`, e.g. `feat(sigscan): ...`, `fix(installer): ...`, `ci: ...`) for all commit messages and PR titles, and use `<type>/<short-kebab-description>` for branch names (e.g. `feat/windows-pe-patcher`, `fix/macos-gatekeeper`). Enable local hooks once with `git config core.hooksPath .githooks`; CI enforces both rules via `.github/workflows/conventions.yml` and `scripts/check-git-conventions.sh`.
- Before opening or merging a PR, follow `.github/PULL_REQUEST_TEMPLATE.md` (`Problem`, `Change`, `Three bug questions` and `Prevention` for bug fixes, concrete `Verification`) and run an in-house code review against [REVIEW.md](./REVIEW.md) instead of external bots like CodeRabbit, posting the structured **Code Review Summary** comment and any line-anchored inline comments directly onto the GitHub PR via `gh`.

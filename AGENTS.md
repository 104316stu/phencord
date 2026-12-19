# Phencord — Agent & Developer Guide

Phencord is a cross-platform (`macOS arm64 + x86_64`, `Windows x86_64 + arm64`, `Linux x86_64 + arm64`) native Rust mod loader for **Discord Phoenix** (currently shipped on the `Discord Development` channel). It injects a native library (`libphencord.dylib` / `phencord.dll` / `libphencord.so`) into the GPUI-based Discord binary, renders native Vencord-style Settings tabs directly inside Discord's GPUI tree, runs 180 lazy native Rust plugins, applies `.theme.css` themes onto `ManaTheme`, and renders a zero-idle native wallpaper backdrop (Metal on macOS, Win32 on Windows).

> `CLAUDE.md` and `GEMINI.md` are symlinks to this file. Keep all repository-wide instructions here so every AI agent reads the exact same source of truth.

---

## 1. Architecture & Core Flows

### Crate Dependency Overview

```text
phencord-installer (GUI WebView installer, embeds loader + launcher in release)
phencord-launcher  (CLI: check | run | safe | init | install | uninstall | update | download-phoenix)
  ├── phencord-common   (paths, atomic config, rotating 0600 logs, health registry)
  ├── phencord-sigscan  (Mach-O / ELF / PE parsers, signature locators, binary patcher)
  └── phencord-updater  (GitHub Releases beta/nightly checker, Phoenix full.distro downloader)

phencord-loader (injected cdylib: libphencord.dylib / phencord.dll / libphencord.so)
  ├── phencord-common
  ├── phencord-sigscan
  ├── phencord-hook     (ARM64 + x86_64 inline detour & sret hooker, W^X memory, thread park)
  ├── phencord-themes   (.theme.css parser, color math, live ManaTheme applicator)
  ├── phencord-backdrop (macOS Metal & Windows Win32 wallpaper backdrop, safe image decoder, update toast)
  ├── phencord-updater
  └── plugins/          (180 native Rust plugins compiled lazily into phencord-loader)
```

### Runtime Lifecycle Inside Discord Phoenix

1. **Injection & Bootstrap (`crates/phencord-loader/src/lib.rs` + `bootstrap.rs`):**
   - Library ctor (`#[ctor]` on Unix, `DllMain` on Windows) spawns the bootstrap thread so Discord's main thread never stalls.
   - Loads `PhencordConfig` (`phencord-common`), verifies safe-mode flag, initializes rotating `0600` logging, and opens a live image view of the running Discord Phoenix binary (`phencord-sigscan::open_live_main()`).
   - Runs signature scan (or loads validated cache gated by `SCAN_SCHEMA_VERSION`) to locate GPUI widget constructors, User Settings sidebar/content/overlay hooks, `ManaTheme` color table, message/voice/capability functions, plugin hooks, and icon tables.
2. **Native GPUI Settings UI (`settings/` + `gpui/` + `native_input/`):**
   - `settings/` hooks Discord's User Settings sidebar builder, settings page router, and outer overlay renderer. It caches live `*mut Window` / `*mut App` pointers only while Settings is open and validates window liveness (`is_window_alive()`) before every UI refresh.
   - `gpui/` builds native GPUI `RawDiv` / `Builder` / `Action` trees matching Vencord's 1-to-1 layout (`Phencord`, `Plugins`, `Themes`, `Updater`, `Backup & Restore`, plus modal plugin settings popups rendered over the dimmed Settings overlay).
   - `native_input/` captures OS keyboard input (macOS `NSEvent` monitor / Win32 hooks) strictly while an input field inside Phencord Settings is focused, enforces UTF-8 length caps, and blurs automatically when Settings closes or tabs switch.
3. **Lazy Native Plugin System (`plugins/api.rs` + `plugins/api/` + `crates/phencord-loader/src/plugins/` + `plugin_bus/`):**
   - All 180 native plugins declare static metadata (`PluginSpec`, settings schema, category, authors) without allocating hooks at startup.
   - `plugin_bus/` dispatches message/edit/incoming/voice/UI events only to **enabled** plugins. Disabled plugins attach zero hooks and perform zero background work.
   - `plugins/fakenitro/` (`hooks.rs` + safe `incoming.rs`/`outgoing.rs`/`state.rs`) hooks `UserCapabilities` (using `#[repr(C, align(16))]` `AlignedCaps`), emoji/sticker sending, Nitro themes, and streaming quality gates.
4. **Live Themes & Native Backdrop (`theme_hook/` + `phencord-themes` + `phencord-backdrop`):**
   - `phencord-themes` parses Vencord/BetterDiscord `.theme.css` files with cycle/DAG Billion-Laughs protection (`MAX_RESOLVED_LEN`), computes semantic colors, and patches Discord's `ManaTheme` table via immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
   - `phencord-backdrop/src/macos/` attaches an event-driven `CAMetalLayer` child window behind Discord's transparent window with zero idle redraws (with Win32 backdrop/toast in `windows/` + `render_cpu.rs`); `picture.rs` guards image decoding against decompression bombs; `toast/` renders the bottom-right update toast.
   - Hot-reload file watcher in `crates/phencord-loader/src/watcher.rs` watches config/themes while explicitly excluding `plugin-data/`.
5. **Installer, Patcher & Updater (`phencord-installer` + `phencord-launcher` + `phencord-sigscan/src/patcher/` + `phencord-updater`):**
   - `patcher/` performs reversible binary patching: Mach-O `LC_LOAD_DYLIB @executable_path/libphencord.dylib` injection + ad-hoc signing on macOS, `LD_PRELOAD` wrapper + `.phencord-orig` backup on Linux, and PE import/side-by-side DLL placement on Windows.
   - `phencord-installer` renders Vencord-style GUI via `tao` + `wry` (`installer.{html,css,js}` + `main.rs` + `ipc.rs` + `macos_menu.rs` + `actions/`), supports self-contained embedded payloads (`cfg(phencord_embedded_payload)`), and downloads/verifies official Discord Phoenix `full.distro` archives via `phencord-updater/src/phoenix/`.
   - `phencord-updater/src/github/` resolves GitHub Releases across `beta` (`v0.x.y`) and `nightly` (`v0.x.y-nightly.YYYYMMDD.<run>`) channels with SemVer 2.0.0 ordering and SHA-256 verification.

---

## 2. Workspace & Module Map

### Crates

| Path | Key Files & Responsibilities |
|---|---|
| `crates/phencord-common` | `paths.rs` (`PhencordPaths`, symlink-safe `resolve_contained`), `config.rs` (`PhencordConfig`, `UpdateConfig`, sanitization, atomic `0600` save), `logging.rs` (rotating `0600` logger), `health.rs` (subsystem status registry), `windows_shell.rs` (Windows shell/registry integration) |
| `crates/phencord-hook` | `lib.rs` (`InlineHook::attach_into`, `attach_sret_into`, atomic trampoline publication), `arm64.rs` (ARM64 instruction relocation & trampoline builder), `x64.rs` (x86_64 `iced-x86` decoder/relocator), `memory/` (W^X page protection, thread parking, icache flush) |
| `crates/phencord-sigscan` | `lib.rs`, `image.rs` (`BinaryImage`), `macho.rs`, `elf.rs`, `pe.rs`, `arch_arm64.rs`, `arch_x64.rs`, `func_decode/`, `locate/` (`locate_all()`, `SCAN_SCHEMA_VERSION`), `locate_settings/`, `locate_gpui/`, `locate_fakenitro/`, `locate_plugins/`, `patcher/` (reversible OS patching) |
| `crates/phencord-themes` | `aliases.rs`, `css.rs` (`.theme.css` parser, `@meta` headers, Billion-Laughs safe `var()` resolver), `color.rs` (hex/rgba/hsl color math), `engine/` (`ThemeEngine`, `ManaTheme` semantic table applicator) |
| `crates/phencord-backdrop` | `lib.rs` (UNC/path guards), `macos/` (event-driven Metal `CAMetalLayer` backdrop, `AutoreleasePool`, `OwnedId`), `windows/` + `render_cpu.rs` (native Win32 backdrop & CPU renderer), `linux.rs`, `picture.rs` (dimension + allocation-bounded image decoder), `toast/` (native bottom-right update toast) |
| `crates/phencord-updater` | `lib.rs` (`UpdateBannerState`, `compute_banner`, `BUILD_CHANNEL`, `BUILD_COMMIT`), `github/` (`UpdateChannel`, `check_release`, `select_beta_release`, `select_nightly_release`, `is_update_available`, `is_standalone_installer_asset`, `validate_release_asset_name`, SHA-256 check), `phoenix/` (Discord CDN manifest fetch, SHA-256-before-decompression, Tar-Slip safe atomic swap), `build.rs` |
| `crates/phencord-loader` | `lib.rs` (ctor/`DllMain`), `bootstrap.rs`, `watcher.rs` (hot-reload watcher), `settings/` (User Settings hooks, window lifetime guards), `gpui/` (`Builder`, `Action`, `RawDiv`, `dispatch_action()`, Vencord 1-to-1 Settings UI & modals), `native_input/` (focused keyboard capture & editing), `theme_hook/` (lock-free `AtomicPtr<FastEntry>` color override), `plugin_bus/` (event router & lazy hook registry), `plugins/` (compiles `plugins/` registry), `rpc_ipc/`, `open_in_app.rs`, `narrator.rs`, `spotify.rs`, `system_badge.rs` |
| `crates/phencord-launcher` | `main.rs` (CLI commands), `platform/` (macOS/Linux/Windows Phoenix discovery, shadow/APC/LD_PRELOAD launch, uninstall), `build.rs` (Windows PE icon/version resource) |
| `crates/phencord-installer` | `main.rs` (`tao` + `wry` window, strict CSP, navigation & `NewWindowResponse::Deny` guards), `ipc.rs` (`InFlightGuard`, IPC command router), `macos_menu.rs` (`muda` native macOS menu bar), `installer.{html,css,js}` (compile-time inlined DOM-only UI, zero `innerHTML`), `actions/` (`mod`, `ops`, `payload`, `target`, `update`, `tests`: install/uninstall/repair/download-phoenix/self-update, embedded payload materialization, `validate_phoenix_target`, `validate_external_url`), `tests.rs`, `build.rs` |

### Plugins, Assets, Themes & Scripts

| Path | Purpose |
|---|---|
| `plugins/api.rs` + `plugins/api/` | `NativePlugin` trait, `PluginSpec`, `PluginContext`, typed settings schema, per-plugin JSON store |
| `plugins/fakenitro/` | Native FakeNitro implementation (`mod.rs`, `hooks.rs`, `incoming.rs`, `outgoing.rs`, `state.rs`, `tests.rs`) |
| `plugins/<group>/` | 10 thematic group directories (`chat_input/`, `core_api/`, `css_theming/`, `message_pipeline/`, `network_urls/`, `notifications_state/`, `permissions_rpc_dev/`, `ui_rendering_a/`, `ui_rendering_b/`, `voice_audio/`) covering all **180 built-in native Rust plugins** |
| `themes/` | Built-in starter `.theme.css` theme (`phencord-glass.theme.css`) |
| `assets/` | App icons (`phencord.svg` vector source, `Phencord.icns`, `phencord.ico`, `phencord.png`, `phencord-128.png`) and Retina DMG background (`dmg-background.png`) |
| `scripts/` | `check-file-lines.sh`, `check-git-conventions.sh`, `package-macos.sh`, `create-dmg.sh`, `gen-dmg-background.m`, `package-windows.ps1`, `package-linux.sh`, `install.sh`, `install.ps1` |
| `.github/workflows/` | `ci.yml` (line-limit check + Linux/macOS/Windows tests + strict clippy), `conventions.yml`, `release.yml` (Beta `v0.x.y` releases), `nightly.yml` (scheduled daily / manual `v0.x.y-nightly.YYYYMMDD.<run>` prereleases from `main`) |

### Key Architectural Entry Points

| Symbol | Role | Location |
|---|---|---|
| `PluginContext` / `PluginSpec` / `NativePlugin` | Native plugin contract, settings schema, store, and hook capabilities | `plugins/api.rs` (`plugins/api/`) |
| `Builder` / `Action` / `RawDiv` / `dispatch_action()` | Native GPUI settings page & modal builder (Vencord 1-to-1 UI) | `crates/phencord-loader/src/gpui/` |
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
  - Whole crates: `phencord-installer`, `phencord-updater` (`#![forbid(unsafe_code)]`), plus `phencord-common` and `phencord-launcher` on non-Windows (`#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]`, with `phencord-common::{config,health,logging,paths}` forbidden on all platforms).
  - Pure-safe modules inside FFI crates: `phencord-sigscan` (`patcher`, `locate*`, `arch_*`, `func_decode`), `phencord-themes` (`aliases`, `color`, `css`), `phencord-backdrop` (`picture`, `render_cpu`, `linux`), `phencord-loader` (`rpc_ipc`, `watcher`, all 179 native plugins + lifecycle/dispatch/registry/support, `fakenitro/{incoming,outgoing,state}`, and all GPUI pages, modals, cards, cache, state, and dispatch modules).
- **When `unsafe` is genuinely required** (inline hooks in `phencord-hook`, live image readers in `phencord-sigscan`, low-level GPUI/ObjC/Win32 FFI in `phencord-loader`/`phencord-backdrop`, `ManaTheme` writes in `phencord-themes/src/engine/semantic.rs`, `plugins/fakenitro/hooks.rs`, or Windows COM/APC in `windows_shell`/`launch`): isolate it inside the smallest possible private helper or RAII/scoped wrapper with a safe API, and explain the upheld invariant in a `// SAFETY:` comment.

### FFI, Hook & Memory Safety Invariants
1. **Atomic trampoline publication:** Always install hooks through `InlineHook::attach_into` or `InlineHook::attach_sret_into`, which publishes the trampoline into `&AtomicUsize` (`Ordering::Release`) strictly **before** overwriting target prologue bytes. Never attach first and store the trampoline afterward.
2. **GPUI lifetime & input focus:** Never dereference cached GPUI `*mut Window` / `*mut App` outside guarded callbacks. Always check `settings::is_open()` and `is_window_alive()`, and call `native_input::blur()` whenever Settings closes or tabs switch.
3. **Unaligned & aligned FFI structs:** Keep `write_unaligned` for `StyleRefinement` fields in `gpui/{style,raw_div,builder}.rs`, keep `#[repr(C, align(16))]` (`AlignedCaps`) for `UserCapabilities` copies in `plugins/fakenitro/hooks.rs`, and keep immutable `AtomicPtr<FastEntry>` snapshots in `theme_hook/`.
4. **ObjC / Metal lifecycle (`phencord-backdrop`):** Wrap background thread ObjC calls in `AutoreleasePool`, retain/release `CAMetalLayer` and `NSWindow` via `OwnedId`, and verify window membership in `NSApp.windows` before removing child windows.
5. **Lazy zero-overhead plugins:** Disabled native plugins must attach **zero** hooks and perform zero background work. Hot message hooks (`on_outgoing_message`, `on_edit_message`, `on_incoming_message`) must never perform synchronous disk I/O (`save_store`/`load_store`). Keep `plugin-data/` excluded from the hot-reload file watcher in `crates/phencord-loader/src/watcher.rs`.

### Security Boundaries
- **Installer WebView (`crates/phencord-installer`):** Zero `innerHTML` in `installer.html` and `installer.js` (use DOM `createElement`/`textContent`/`replaceChildren`), keep strict CSP, `with_navigation_handler`, `with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)`, `InFlightGuard` (`ipc.rs`), `validate_phoenix_target` (`actions/target.rs`), and `validate_external_url` (`actions/update.rs`, `https://` only, no `cmd /C start`).
- **Updater & Online Themes:** Enforce `https://`, SSRF IP/localhost blocking, timeouts, `redirects(0)`, bounded response reads, plain release asset filename validation + `resolve_contained`, and SHA-256 verification strictly **before** archive decompression/extraction (`phoenix/`), blocking Tar-Slip symlinks/hardlinks.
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

#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]

mod check_actions;
mod platform;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use phencord_common::paths::file_sha256;
use phencord_common::{PhencordConfig, PhencordPaths};
use phencord_sigscan::{locate_all, patcher, BinaryImage};
use phencord_updater::{
    check_release, current_discord_arch, current_discord_platform, download_and_extract_phoenix,
    fetch_phoenix_manifest, is_update_available, UpdateChannel, BUILD_CHANNEL, BUILD_COMMIT,
    CURRENT_VERSION,
};

const SAMPLE_GLASS_THEME: &str = include_str!("../../../themes/phencord-glass.theme.css");

fn print_usage() {
    println!(
        "Phencord v{CURRENT_VERSION} - cross-platform Desktop mod loader for Discord Phoenix\n\
         \n\
         Usage:\n\
           phencord install [--app <path>] [--dylib <path>]\n\
           phencord uninstall [--app <path>]\n\
           phencord run [--app <path>] [--safe] [--dylib <path>]\n\
           phencord safe [--app <path>] [--dylib <path>]\n\
           phencord check [--app <path>] [--json]\n\
           phencord download-phoenix [--out <dir>]\n\
           phencord update\n\
           phencord init"
    );
}

fn ensure_starter_assets(paths: &PhencordPaths) -> Result<()> {
    paths.ensure_dirs()?;
    if !paths.config_file.exists() {
        PhencordConfig::default().save(&paths.config_file)?;
    }
    let glass_path = paths.themes_dir.join("phencord-glass.theme.css");
    if !glass_path.exists() {
        fs::write(&glass_path, SAMPLE_GLASS_THEME)?;
    }
    Ok(())
}

fn resolve_loader_library(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        if p.exists() {
            return Ok(p);
        }
        bail!("loader library not found at {}", p.display());
    }
    let lib_name = platform::loader_filename();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join(lib_name);
            if beside.exists() {
                return Ok(beside);
            }
            let deps = dir.join("deps").join(lib_name);
            if deps.exists() {
                return Ok(deps);
            }
        }
    }
    bail!("could not locate {lib_name} beside phencord binary; build workspace first or pass --dylib <path>")
}

fn cmd_check(app_arg: Option<PathBuf>, json_out: bool) -> Result<()> {
    let app_path = platform::find_phoenix_app(app_arg)?;
    let exe_path = platform::resolve_executable(&app_path)?;

    let t0 = Instant::now();
    let sha = file_sha256(&exe_path)?;
    let bytes = fs::read(&exe_path)
        .with_context(|| format!("failed to read executable {}", exe_path.display()))?;
    let image = BinaryImage::from_bytes(&bytes)?;
    let report = locate_all(&image);
    let elapsed = t0.elapsed();

    if json_out {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("Binary:     {}", exe_path.display());
    println!("SHA-256:    {sha}");
    println!(
        "Format:     {:?} / {:?} (base {:#x}, .text {:.1} MiB, {} functions)",
        report.format,
        report.arch,
        report.base_va,
        report.text_size as f64 / (1024.0 * 1024.0),
        report.function_count
    );
    println!("Scan time:  {:.1} ms", elapsed.as_secs_f64() * 1000.0);
    println!();

    match &report.access_gate {
        Ok(g) => println!(
            "[OK]   access_gate  -> {} evaluator(s) {:?} (experiments: {:?})",
            g.evaluator_rvas.len(),
            g.evaluator_rvas
                .iter()
                .map(|r| format!("{r:#x}"))
                .collect::<Vec<_>>(),
            g.matched_experiments
        ),
        Err(e) => println!("[FAIL] access_gate  -> {e}"),
    }

    match &report.mana_theme {
        Ok(m) => println!(
            "[OK]   mana_theme   -> {} ref(s) {:?}, active={:?}, global={:?} (sz={:#x}), get_mut={:?}, get={:?} (table={:#x}, candidates={})",
            m.mana_theme_ref_rvas.len(),
            m.mana_theme_ref_rvas
                .iter()
                .map(|r| format!("{r:#x}"))
                .collect::<Vec<_>>(),
            m.active_theme_rva.map(|r| format!("{r:#x}")),
            m.global_theme_rva.map(|r| format!("{r:#x}")),
            m.mana_theme_bytes,
            m.semantic_get_mut_rva.map(|r| format!("{r:#x}")),
            m.semantic_get_rva.map(|r| format!("{r:#x}")),
            m.semantic_table_bytes,
            m.semantic_anchor_count
        ),
        Err(e) => println!("[FAIL] mana_theme   -> {e}"),
    }

    match &report.gateway {
        Ok(gw) => println!(
            "[OK]   gateway      -> adopt {:?}, dispatch {:?}",
            gw.socket_adopt_rvas
                .iter()
                .map(|r| format!("{r:#x}"))
                .collect::<Vec<_>>(),
            gw.dispatch_observer_rvas
                .iter()
                .map(|r| format!("{r:#x}"))
                .collect::<Vec<_>>()
        ),
        Err(e) => println!("[FAIL] gateway      -> {e}"),
    }

    match &report.settings {
        Ok(s) => {
            println!(
                "[OK]   settings     -> guards={:?}, section={:?} (page_off={:?}), sidebar={:?}, overlay={:?} (vec_push={:?}, defer={:?}, layer_prio={:?}, mark_modal={:?}), win_dirty={:?} (inv={:?}, ref={:?}), push={:?} (entry_sz={:?}), row={:?} (click_vt={:?}+{:?}), heading={:?}, exp={:?}, sep={:?}, selected={:?}@{:?}, setter={:?}, changed={:?}, select={:?}, notify={:?}, title={:?}/{:?}, icons={:?}",
                s.visibility_guards
                    .iter()
                    .map(|g| format!("{:#x}", g.cmp_rva))
                    .collect::<Vec<_>>(),
                s.section_rva.map(|r| format!("{r:#x}")),
                s.page_offset.map(|o| format!("{o:#x}")),
                s.sidebar_rva.map(|r| format!("{r:#x}")),
                s.overlay_render_rva.map(|r| format!("{r:#x}")),
                s.overlay_vec_push_rva.map(|r| format!("{r:#x}")),
                s.overlay_deferred_into_any_rva.map(|r| format!("{r:#x}")),
                s.overlay_with_layer_priority_rva.map(|r| format!("{r:#x}")),
                s.overlay_mark_modal_rva.map(|r| format!("{r:#x}")),
                s.window_set_dirty_rva.map(|r| format!("{r:#x}")),
                s.window_invalidator_off.map(|o| format!("{o:#x}")),
                s.window_refreshing_off.map(|o| format!("{o:#x}")),
                s.push_rva.map(|r| format!("{r:#x}")),
                s.entry_size.map(|o| format!("{o:#x}")),
                s.row_rva.map(|r| format!("{r:#x}")),
                s.click_vtable_rva.map(|r| format!("{r:#x}")),
                s.click_offset.map(|o| format!("{o:#x}")),
                s.heading_rva.map(|r| format!("{r:#x}")),
                s.experience_desc_rva.map(|r| format!("{r:#x}")),
                s.separator_tag,
                s.selected_rva.map(|r| format!("{r:#x}")),
                s.selected_call_rva.map(|r| format!("{r:#x}")),
                s.setter_rva.map(|r| format!("{r:#x}")),
                s.page_changed_rva.map(|r| format!("{r:#x}")),
                s.select_rva.map(|r| format!("{r:#x}")),
                s.app_notify_rva.map(|r| format!("{r:#x}")),
                s.page_name_rva.map(|r| format!("{r:#x}")),
                s.title_helper_rva.map(|r| format!("{r:#x}")),
                s.icons,
            );
        }
        Err(e) => println!("[FAIL] settings     -> {e}"),
    }

    match &report.gpui {
        Ok(g) => {
            println!(
                "[OK]   gpui         -> loc={:#x}, div_new={:#x}, flex={:#x}, flex_col={:#x}, gap={:?}, style_mut={:?}, div_id={:?}, inter={:?}, child_div={:#x}, child_btn={:?}, child_str={:?}, img=({:?}, {:?}, {:?}), select=({:?}, {:?}, {:?}, sel={:?}, ph={:?}, chg={:?}), into_any={:#x}, st_any={:?}, push_any={:?}, occlude={:?}, md_off={:?}, vec_grow={:?}, hovered={:?}, text_block={:#x}, sw_new={:#x} (lbl={:#x}, desc={:#x}, chg={:#x}), sw_div={:#x}, btn_new={:#x} (clk={:#x}, var={:?}, scale={:?}, icon={:?}, io={:?}, isz={:?}, lbl={:?}, minw={:?}, bg={:?}, brd={:?}, fg={:?}, hfg={:?}, h={:?}, px={:?}), action_row={:#x}",
                g.caller_loc_rva,
                g.div_new_rva,
                g.div_flex_rva,
                g.div_flex_col_rva,
                g.div_gap_rva.map(|r| format!("{r:#x}")),
                g.div_style_mut_rva.map(|r| format!("{r:#x}")),
                g.div_id_rva.map(|r| format!("{r:#x}")),
                g.div_interactivity_rva.map(|r| format!("{r:#x}")),
                g.div_child_div_rva,
                g.div_child_button_rva.map(|r| format!("{r:#x}")),
                g.div_child_str_rva.map(|r| format!("{r:#x}")),
                g.img_from_url_rva.map(|r| format!("{r:#x}")),
                g.img_into_element_rva.map(|r| format!("{r:#x}")),
                g.div_child_img_rva.map(|r| format!("{r:#x}")),
                g.select_new_rva.map(|r| format!("{r:#x}")),
                g.select_options_rva.map(|r| format!("{r:#x}")),
                g.div_child_select_rva.map(|r| format!("{r:#x}")),
                g.select_selected_off.map(|o| format!("{o:#x}")),
                g.select_placeholder_off.map(|o| format!("{o:#x}")),
                g.select_on_change_off.map(|o| format!("{o:#x}")),
                g.div_into_any_rva,
                g.stateful_into_any_rva.map(|r| format!("{r:#x}")),
                g.div_push_any_rva.map(|r| format!("{r:#x}")),
                g.interactivity_occlude_off.map(|o| format!("{o:#x}")),
                g.mouse_down_vec_off.map(|o| format!("{o:#x}")),
                g.raw_vec_grow_rva.map(|r| format!("{r:#x}")),
                g.hitbox_is_hovered_rva.map(|r| format!("{r:#x}")),
                g.text_block_rva,
                g.switch_new_rva,
                g.switch_label_off,
                g.switch_desc_off,
                g.switch_on_change_off,
                g.switch_into_div_rva,
                g.button_new_rva,
                g.button_on_click_off,
                g.button_variant_off.map(|o| format!("{o:#x}")),
                g.button_scale_off.map(|o| format!("{o:#x}")),
                g.button_icon_off.map(|o| format!("{o:#x}")),
                g.button_icon_only_off.map(|o| format!("{o:#x}")),
                g.button_icon_size_off.map(|o| format!("{o:#x}")),
                g.button_label_off.map(|o| format!("{o:#x}")),
                g.button_min_width_off.map(|o| format!("{o:#x}")),
                g.button_bg_off.map(|o| format!("{o:#x}")),
                g.button_border_off.map(|o| format!("{o:#x}")),
                g.button_fg_off.map(|o| format!("{o:#x}")),
                g.button_hover_fg_off.map(|o| format!("{o:#x}")),
                g.button_height_off.map(|o| format!("{o:#x}")),
                g.button_pad_x_off.map(|o| format!("{o:#x}")),
                g.action_row_rva,
            );
            if let Some(st) = g.style {
                println!(
                    "       style        -> bytes={:#x}, fw={:#x}, fs={:#x}, lh={:#x}, col={:#x}, grow={:#x}, shrink={:#x}, op={:#x}, bw={:#x}, rad={:#x}, bg={:#x}, pad={:#x}, gap={:#x}, inset={:#x}, sz={:#x}, min={:#x}, max={:#x}, mar={:#x}, bcol={:#x}, ov={:#x}, pos={:#x}, wrap={:#x}, align={:#x}, just={:#x}, cur={:#x}",
                    st.bytes, st.font_weight, st.font_size, st.line_height, st.text_color,
                    st.flex_grow, st.flex_shrink, st.opacity, st.border_widths, st.corner_radii,
                    st.background, st.padding, st.gap, st.inset, st.size, st.min_size, st.max_size,
                    st.margin, st.border_color, st.overflow, st.position, st.flex_wrap, st.align_items,
                    st.justify_content, st.mouse_cursor,
                );
            } else {
                println!("       style        -> NONE");
            }
        }
        Err(e) => println!("[FAIL] gpui         -> {e}"),
    }

    match &report.fake_nitro {
        Ok(f) => println!(
            "[OK]   fake_nitro   -> ({}/{}) feat={:?}, caps={:?}, stream={:?}, themes={:?}, emoji={:?}, sticker={:?}, create_msg={:?}, sched_msg={:?}, parse_json={:?}, edit_poll={:?}, str_val={:?}, msg_in={:?}, ctx={:?}, perms={:?}, golive_promo={:?}, typing={:?}",
            f.resolved_count(),
            phencord_sigscan::FakeNitroSigs::TOTAL_HOOKS,
            f.has_premium_feature_rva.map(|r| format!("{r:#x}")),
            f.build_user_caps_rva.map(|r| format!("{r:#x}")),
            f.can_stream_core_rva.map(|r| format!("{r:#x}")),
            f.custom_themes_nitro_rva.map(|r| format!("{r:#x}")),
            f.emoji_disabled_reason_rva.map(|r| format!("{r:#x}")),
            f.sticker_pack_disabled_rva.map(|r| format!("{r:#x}")),
            f.create_message_to_value_rva.map(|r| format!("{r:#x}")),
            f.sched_message_to_value_rva.map(|r| format!("{r:#x}")),
            f.parse_json_value_rva.map(|r| format!("{r:#x}")),
            f.edit_message_poll_rva.map(|r| format!("{r:#x}")),
            f.json_str_to_value_rva.map(|r| format!("{r:#x}")),
            f.from_str_message_rva.map(|r| format!("{r:#x}")),
            f.emoji_ctx_builder_rva.map(|r| format!("{r:#x}")),
            f.channel_perms_rva.map(|r| format!("{r:#x}")),
            f.golive_promo_guard_rva.map(|r| format!("{r:#x}")),
            f.trigger_typing_rva.map(|r| format!("{r:#x}")),
        ),
        Err(e) => println!("[FAIL] fake_nitro   -> {e}"),
    }

    match &report.plugin_hooks {
        Ok(p) => {
            println!(
                "[OK]   plugin_hooks -> sound={:?}, call_idle={:?}, gateway_dispatch={:?}, voice_join={:?}, experiments={:?}, presence={:?}",
                p.sound_cmd_send_rva.map(|r| format!("{r:#x}")),
                p.call_idle_poll_rva.map(|r| format!("{r:#x}")),
                p.gateway_dispatch_rva.map(|r| format!("{r:#x}")),
                p.voice_join_guard_rva.map(|r| format!("{r:#x}")),
                p.experiments_page_vis_rva.map(|r| format!("{r:#x}")),
                p.presence_update_rva.map(|r| format!("{r:#x}")),
            );
            println!(
                "       wave2_ui     -> expand_roles={:?}, typing_anim=({:?}, {:?}), loading_quotes=({:?}, branch={:?}), mosaic=({:?}, single={:?}, grow={:?})",
                p.expand_roles_rva.map(|r| format!("{r:#x}")),
                p.typing_dots_anim_patch.as_ref().map(|c| format!("{:#x}", c.rva)),
                p.typing_dots_leaf_anim_patch.as_ref().map(|c| format!("{:#x}", c.rva)),
                p.translate_i18n_rva.map(|r| format!("{r:#x}")),
                p.loading_quote_branch_patch.as_ref().map(|c| format!("{:#x}", c.rva)),
                p.mosaic_layout_rva.map(|r| format!("{r:#x}")),
                p.mosaic_single_row_rva.map(|r| format!("{r:#x}")),
                p.mosaic_row_grow_rva.map(|r| format!("{r:#x}")),
            );
            println!(
                "       client       -> message_alert={:?}, afk=({:?}, {:?}), remote_volume={:?}, select_channel={:?}, voice_tick={:?}, streamer_mode=(set={:?}, get={:?})",
                p.client.message_alert_rva.map(|r| format!("{r:#x}")),
                p.client.afk_move_rva.map(|r| format!("{r:#x}")),
                p.client.afk_disconnect_rva.map(|r| format!("{r:#x}")),
                p.client.remote_volume_rva.map(|r| format!("{r:#x}")),
                p.client.select_channel_rva.map(|r| format!("{r:#x}")),
                p.client.voice_tick_rva.map(|r| format!("{r:#x}")),
                p.client.streamer_set_rva.map(|r| format!("{r:#x}")),
                p.client.streamer_get_rva.map(|r| format!("{r:#x}")),
            );
        }
        Err(e) => println!("[FAIL] plugin_hooks -> {e}"),
    }
    check_actions::print_actions_report(&report.actions);
    Ok(())
}

fn cmd_run(app_arg: Option<PathBuf>, dylib_arg: Option<PathBuf>, safe_mode: bool) -> Result<()> {
    let paths = PhencordPaths::resolve()?;
    ensure_starter_assets(&paths)?;
    let app_path = platform::find_phoenix_app(app_arg)?;
    let loader_lib = resolve_loader_library(dylib_arg)?;

    println!("Phencord home: {}", paths.root.display());
    println!("Phoenix app:   {}", app_path.display());
    println!("Loader lib:    {}", loader_lib.display());
    if safe_mode {
        println!("Mode:          SAFE MODE (access gate only)");
    }

    platform::launch_with_loader(&paths, &app_path, &loader_lib, safe_mode)
}

fn cmd_download_phoenix(out_arg: Option<PathBuf>) -> Result<()> {
    let paths = PhencordPaths::resolve()?;
    ensure_starter_assets(&paths)?;
    let plat = current_discord_platform();
    let arch = current_discord_arch();
    println!("Checking official Discord Phoenix manifest ({plat}/{arch})...");
    let manifest = fetch_phoenix_manifest(plat, arch)?;
    println!(
        "Found Discord Phoenix v{} ({:.1} MiB, sha256={}...)",
        manifest.version,
        manifest.size as f64 / (1024.0 * 1024.0),
        &manifest.sha256[..12]
    );
    let dest = out_arg.unwrap_or_else(|| paths.root.join("phoenix"));
    println!("Downloading, verifying SHA-256, and extracting into {}...", dest.display());
    let installed = download_and_extract_phoenix(&manifest, &dest)?;
    println!("Discord Phoenix v{} ready at {}", manifest.version, installed.display());
    Ok(())
}

fn cmd_update(channel_override: Option<&str>) -> Result<()> {
    let paths = PhencordPaths::resolve()?;
    let cfg = PhencordConfig::load_or_default(&paths.config_file)?;
    let channel = UpdateChannel::parse(channel_override.unwrap_or(&cfg.updates.channel));
    println!(
        "Current Phencord build: v{CURRENT_VERSION} (channel={BUILD_CHANNEL}, commit={})",
        if BUILD_COMMIT.is_empty() {
            "unknown"
        } else {
            BUILD_COMMIT
        }
    );
    println!(
        "Checking GitHub {} releases ({})...",
        channel.label(),
        cfg.updates.github_repo
    );
    match check_release(&cfg.updates.github_repo, channel) {
        Ok(rel) => {
            if is_update_available(
                CURRENT_VERSION,
                BUILD_COMMIT,
                BUILD_CHANNEL,
                channel,
                &rel,
            ) {
                println!("New {} release available: {}", channel.label(), rel.version);
                println!("Release page: {}", rel.html_url);
                if let Some(asset) = rel.platform_asset_url {
                    println!("Platform package: {asset}");
                }
            } else {
                println!(
                    "Phencord is up to date (latest {}: {}).",
                    channel.label(),
                    rel.version
                );
            }
        }
        Err(e) => println!("Could not check GitHub releases: {e}"),
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        return Ok(());
    }

    let cmd = args[0].as_str();
    let mut app_arg: Option<PathBuf> = None;
    let mut dylib_arg: Option<PathBuf> = None;
    let mut out_arg: Option<PathBuf> = None;
    let mut channel_arg: Option<String> = None;
    let mut safe_mode = cmd == "safe";
    let mut json_out = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--app" if i + 1 < args.len() => {
                app_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--dylib" | "--loader" if i + 1 < args.len() => {
                dylib_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--channel" if i + 1 < args.len() => {
                channel_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--safe" => {
                safe_mode = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                bail!("unknown argument: {other}");
            }
        }
    }

    match cmd {
        "init" => {
            let paths = PhencordPaths::resolve()?;
            ensure_starter_assets(&paths)?;
            println!("Initialized Phencord home at {}", paths.root.display());
            Ok(())
        }
        "check" => cmd_check(app_arg, json_out),
        "run" | "safe" => cmd_run(app_arg, dylib_arg, safe_mode),
        "download-phoenix" => cmd_download_phoenix(out_arg),
        "update" => cmd_update(channel_arg.as_deref()),
        "install" | "install-app" => {
            let paths = PhencordPaths::resolve()?;
            ensure_starter_assets(&paths)?;
            let app_path = platform::find_phoenix_app(app_arg)?;
            let loader_lib = resolve_loader_library(dylib_arg)?;
            let msg = patcher::patch_install(&app_path, &loader_lib)?;
            #[cfg(target_os = "windows")]
            if let Ok(exe_path) = platform::resolve_executable(&app_path) {
                let self_exe = env::current_exe().ok();
                if let Err(e) = phencord_common::windows_shell::register_windows_installation(
                    &exe_path,
                    &paths,
                    CURRENT_VERSION,
                    self_exe.as_deref(),
                ) {
                    eprintln!("Warning: Windows Control Panel/Start Menu registration skipped: {e}");
                }
            }
            println!("{msg}");
            Ok(())
        }
        "uninstall" => {
            let paths = PhencordPaths::resolve()?;
            let msg = match platform::find_phoenix_app(app_arg) {
                Ok(app_path) => patcher::unpatch_install(&app_path)?,
                Err(_) => "Discord Phoenix binary already removed; cleaned up Phencord registration".to_owned(),
            };
            platform::uninstall(&paths)?;
            println!("{msg}");
            Ok(())
        }
        other => {
            bail!("unknown command '{other}'. Run `phencord --help`.");
        }
    }
}

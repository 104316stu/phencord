//! Decisions taken once per process start: does Phencord boot here at all, and is this a Safe Mode start.

use std::env;
use std::path::Path;

use phencord_common::PhencordConfig;

/// Discord starts its own executable a second time, without arguments, to collect crash dumps.
/// It marks that process with this variable, and never opens a window or a gateway there.
const CRASH_REPORTER_ENV: &str = "DISCORD_DESKTOP_CRASH_REPORTER";

/// Id of the process whose Safe Mode request was already taken out of the config.
const SAFE_START_ENV: &str = "PHENCORD_SAFE_START_PID";

/// Returns true only for the primary Discord Phoenix host process (never CEF/Media/Crash helpers).
pub(crate) fn is_host_process() -> bool {
    let exe_name = env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    is_host(
        &exe_name,
        env::args(),
        env::var_os(CRASH_REPORTER_ENV).is_some(),
    )
}

fn is_host(
    exe_name: &str,
    mut args: impl Iterator<Item = String>,
    serves_crash_reports: bool,
) -> bool {
    let name = exe_name.to_ascii_lowercase();
    !serves_crash_reports
        && !name.contains("helper")
        && !name.contains("crash")
        && !args.any(|arg| arg.starts_with("--type="))
}

/// Says whether this start runs in Safe Mode, and takes a "Safe Mode (Next Launch)" request out of the
/// saved config: the settings page that could switch it off does not exist during a Safe Mode start.
pub(crate) fn is_safe_start(cfg: &mut PhencordConfig, config_file: &Path) -> bool {
    let pid = std::process::id().to_string();
    if std::mem::take(&mut cfg.safe_mode) {
        if let Err(e) = cfg.save(config_file) {
            log::warn!("safe mode: request stays in the config, the next start is safe too: {e:#}");
        }
        // Discord on macOS executes itself again to set its malloc options when it was not started by
        // Launch Services. The process id stays, so the second image still knows the answer.
        env::set_var(SAFE_START_ENV, pid);
        return true;
    }
    env::var(SAFE_START_ENV).is_ok_and(|marked| marked == pid)
        || env::var("PHENCORD_SAFE_MODE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn args(list: &[&str]) -> std::vec::IntoIter<String> {
        list.iter()
            .map(|a| (*a).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn only_the_ui_process_is_a_host() {
        let exe = "DiscordDevelopment.exe";
        assert!(is_host(exe, args(&[exe, "--multi-instance"]), false));
        assert!(is_host(
            "Discord Development",
            args(&["Discord Development"]),
            false
        ));

        // Same executable and no arguments, only the variable tells the crash reporter apart.
        assert!(!is_host(exe, args(&[exe]), true));
        assert!(!is_host(exe, args(&[exe, "--type=renderer"]), false));
        assert!(!is_host("Discord Development Helper", args(&[]), false));
        assert!(!is_host("discord_crash_handler", args(&[]), false));
    }

    const STAGE: &str = "PHENCORD_TEST_SAFE_STAGE";
    const FILE: &str = "PHENCORD_TEST_SAFE_CONFIG";

    /// This test binary, running only [`safe_mode_request_covers_one_start`] as the given stage.
    fn start(stage: &str, file: &Path) -> Command {
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args(["--exact", "--nocapture"])
            .arg("boot_gate::tests::safe_mode_request_covers_one_start")
            .env(STAGE, stage)
            .env(FILE, file);
        cmd
    }

    /// Every start is a real process, because the answer depends on the process id and its variables.
    #[test]
    fn safe_mode_request_covers_one_start() {
        if let Ok(stage) = env::var(STAGE) {
            let file = std::path::PathBuf::from(env::var_os(FILE).unwrap());
            let mut cfg = PhencordConfig::load_or_default(&file).unwrap();
            println!("{stage} start safe={}", is_safe_start(&mut cfg, &file));
            #[cfg(unix)]
            if stage == "first" {
                use std::os::unix::process::CommandExt;
                panic!("exec failed: {}", start("same", &file).exec());
            }
            if stage != "next" {
                // Started by the safe process, so it inherits the marker of that process.
                let next = start("next", &file).output().unwrap();
                print!("{}", String::from_utf8_lossy(&next.stdout));
            }
            return;
        }

        let dir = env::temp_dir().join(format!("phencord-safe-mode-{}", std::process::id()));
        let file = dir.join("config.json");
        let mut requested = PhencordConfig {
            safe_mode: true,
            active_theme: Some("night.theme.css".to_owned()),
            ..Default::default()
        };
        requested.plugins.insert("noF1".to_owned(), true);
        requested.save(&file).unwrap();

        let run = start("first", &file)
            .env_remove("PHENCORD_SAFE_MODE")
            .output();
        let text = String::from_utf8_lossy(&run.unwrap().stdout).into_owned();
        assert!(text.contains("first start safe=true"), "{text}");
        #[cfg(unix)]
        assert!(text.contains("same start safe=true"), "{text}");
        assert!(text.contains("next start safe=false"), "{text}");

        // Nothing but the request itself may change.
        requested.safe_mode = false;
        assert_eq!(PhencordConfig::load_or_default(&file).unwrap(), requested);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

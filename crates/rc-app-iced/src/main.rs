#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! RustCommander (iced edition) entry point.
//!
//! Full CLI parity with legacy `rc-app`:
//!   - `--config-dir <dir>` / `--config-dir=<dir>`
//!   - `--new-window` (independent process, disables persistence)
//!   - `--select` / `-s` / `/S` / `--select=<path>` / `/select,<path>`
//!   - `--new-tab` / `-t` / `/T`
//!   - `/O` (Windows single-instance compat no-op)
//!   - `--software` (or `RC_SOFTWARE_RENDER=1`) -> forces `ICED_BACKEND=tiny-skia`
//!   - `--` end-of-options marker
//!   - Windows `C:\.` drive-root sentinel normalization

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use iced::{Point, Size};
use rc_core::{
    load_toml_or_default, AppConfig, HotlistConfig, KeymapConfig, PersistedTabs, PortablePaths,
    WindowStartMode,
};
use rc_platform::{InstanceMessage, SingleInstanceGuard};
use rc_ui_iced::{BootConfig, LaunchOptions};

struct CliArgs {
    config_dir: Option<PathBuf>,
    new_window: bool,
    select: bool,
    new_tab: bool,
    software: bool,
    paths: Vec<PathBuf>,
}

fn strip_wrapping_quotes(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(s)
}

fn normalize_cli_path(raw: &str) -> Option<PathBuf> {
    let cleaned = strip_wrapping_quotes(raw);
    #[cfg(windows)]
    let normalized = {
        if let Some(base) = cleaned.strip_suffix(r"\.") {
            if base.len() == 2 && base.as_bytes()[1] == b':' {
                format!(r"{base}\")
            } else {
                base.to_string()
            }
        } else {
            cleaned.to_string()
        }
    };
    #[cfg(not(windows))]
    let normalized = cleaned.to_string();
    (!normalized.is_empty()).then(|| PathBuf::from(normalized))
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut config_dir = None;
    let mut new_window = false;
    let mut select = false;
    let mut new_tab = false;
    let mut software = std::env::var_os("RC_SOFTWARE_RENDER").is_some_and(|v| v != "0");
    let mut after_double_dash = false;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        if after_double_dash {
            if let Some(p) = normalize_cli_path(&arg) {
                paths.push(p);
            }
            continue;
        }
        let lower = arg.to_ascii_lowercase();
        if arg == "--" {
            after_double_dash = true;
            continue;
        }
        match arg.as_str() {
            "--config-dir" => {
                if let Some(p) = args.next() {
                    config_dir = Some(PathBuf::from(p));
                }
            }
            _ if arg.starts_with("--config-dir=") => {
                let rest = strip_wrapping_quotes(&arg["--config-dir=".len()..]);
                if !rest.is_empty() {
                    config_dir = Some(PathBuf::from(rest));
                }
            }
            "--new-window" => new_window = true,
            "--software" => software = true,
            "--select" | "-s" => select = true,
            "--new-tab" | "-t" => new_tab = true,
            "/S" | "/s" if cfg!(windows) => select = true,
            "/T" | "/t" if cfg!(windows) => new_tab = true,
            "/O" | "/o" if cfg!(windows) => {}
            _ if lower.starts_with("--select=") => {
                select = true;
                if let Some(p) = normalize_cli_path(&arg["--select=".len()..]) {
                    paths.push(p);
                }
            }
            _ if cfg!(windows)
                && (lower.starts_with("/select,") || lower.starts_with("/select=")) =>
            {
                select = true;
                if let Some(p) = normalize_cli_path(&arg["/select,".len()..]) {
                    paths.push(p);
                }
            }
            _ => {
                if let Some(p) = normalize_cli_path(&arg) {
                    paths.push(p);
                }
            }
        }
    }
    CliArgs {
        config_dir,
        new_window,
        select,
        new_tab,
        software,
        paths,
    }
}

fn init_logging(paths: &PortablePaths) {
    let _ = paths.ensure_dirs();
    let log_file = paths.logs_dir.join("rustcommander-iced.log");
    let panic_log = log_file.clone();
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log)
        {
            let _ = writeln!(f, "PANIC: {info}");
        }
        prev_hook(info);
    }));

    match OpenOptions::new().create(true).append(true).open(&log_file) {
        Ok(file) => {
            let _ = tracing_subscriber::fmt()
                .with_writer(std::sync::Mutex::new(file))
                .with_ansi(false)
                .try_init();
        }
        Err(_) => {
            let _ = tracing_subscriber::fmt().try_init();
        }
    }
}

fn main() -> iced::Result {
    let cli = parse_args();
    if cli.software {
        // Must happen before iced creates its compositor (single-threaded here).
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let paths = PortablePaths::resolve(&exe, cli.config_dir.clone()).ensure_writable();
    init_logging(&paths);

    let mut persist_enabled = !cli.new_window;
    let mut instance_guard = if cli.new_window {
        None
    } else {
        match SingleInstanceGuard::acquire_or_forward(
            &paths.config_dir,
            &InstanceMessage {
                paths: cli.paths.clone(),
                select: cli.select,
                new_tab: cli.new_tab,
            },
        ) {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => return Ok(()),
            Err(e) => {
                tracing::warn!(error = %e, "single-instance IPC unavailable; persistence off");
                persist_enabled = false;
                None
            }
        }
    };
    let incoming_rx = instance_guard.as_mut().and_then(|g| g.take_incoming());

    let config: AppConfig = load_toml_or_default(&paths.config_file());
    let hotlist: HotlistConfig = load_toml_or_default(&paths.hotlist_file());
    let keymap: KeymapConfig = load_toml_or_default(&paths.keymap_file());
    let tabs: PersistedTabs = load_toml_or_default(&paths.tabs_file());

    let geo = config.window_geometry;
    let w = if geo.width.is_finite() {
        geo.width.clamp(640.0, 7680.0)
    } else {
        1280.0
    };
    let h = if geo.height.is_finite() {
        geo.height.clamp(420.0, 4320.0)
    } else {
        800.0
    };
    let position = match (geo.x, geo.y) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() && x > -30000.0 && y > -30000.0 => {
            Some(Point::new(x, y))
        }
        _ => None,
    };

    let ui_font = (!config.ui_font_family.trim().is_empty())
        .then(|| Box::leak(config.ui_font_family.clone().into_boxed_str()) as &'static str);

    let launch = LaunchOptions {
        maximized: config.window_start_mode == WindowStartMode::AlwaysMaximized || geo.maximized,
        size: Size::new(w, h),
        position,
        ui_font,
        incoming_rx,
    };

    rc_ui_iced::run(
        BootConfig {
            config,
            paths,
            hotlist,
            keymap,
            tabs,
            initial_left: cli.paths.first().cloned(),
            initial_right: cli.paths.get(1).cloned(),
            initial_select: cli.select,
            persist_enabled,
        },
        launch,
    )
}

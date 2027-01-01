#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! RustCommander (iced edition) entry point.
//!
//! Responsibilities (keep this file thin):
//!   1. parse CLI, resolve portable paths, init logging
//!   2. single-instance handshake (forward paths to a running instance and exit)
//!   3. load config / tabs, choose renderer, hand over to `rc_ui_iced::run`
//!
//! Renderer selection: iced tries `wgpu` first and falls back to `tiny-skia` (pure CPU)
//! automatically. `--software` / `RC_SOFTWARE_RENDER=1` forces `tiny-skia`, which is the
//! recommended mode inside GPU-less VMs (PVE + RDP/SPICE/noVNC).

use std::fs::OpenOptions;
use std::path::PathBuf;

use iced::Size;
use rc_core::{load_toml_or_default, AppConfig, PersistedTabs, PortablePaths, WindowStartMode};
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

fn parse_args() -> CliArgs {
    // TODO(M5): port the full parser from crates/rc-app/src/main.rs (`/O`, `/T`, `/L=`,
    //           `--` handling, Windows `C:\.` sentinel normalization).
    let mut cli = CliArgs {
        config_dir: None,
        new_window: false,
        select: false,
        new_tab: false,
        software: std::env::var_os("RC_SOFTWARE_RENDER").is_some_and(|v| v != "0"),
        paths: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config-dir" => cli.config_dir = args.next().map(PathBuf::from),
            "--new-window" => cli.new_window = true,
            "--select" => cli.select = true,
            "--new-tab" => cli.new_tab = true,
            "--software" => cli.software = true,
            other => {
                let p = other.trim_matches('"');
                if !p.is_empty() {
                    cli.paths.push(PathBuf::from(p));
                }
            }
        }
    }
    cli
}

fn init_logging(paths: &PortablePaths) {
    let _ = paths.ensure_dirs();
    let log_file = paths.logs_dir.join("rustcommander-iced.log");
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
        // Must happen before iced creates its compositor. Single-threaded at this point.
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let paths = PortablePaths::resolve(&exe, cli.config_dir.clone()).ensure_writable();
    init_logging(&paths);

    let mut persist_enabled = !cli.new_window;
    // Kept alive for the whole process: `run` blocks until the window closes.
    let _instance_guard = if cli.new_window {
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
            Ok(None) => return Ok(()), // forwarded to the running instance
            Err(e) => {
                tracing::warn!(error = %e, "single-instance IPC unavailable; persistence off");
                persist_enabled = false;
                None
            }
        }
    };
    // TODO(M5): take `_instance_guard.take_incoming()` and expose it as a subscription.

    let config: AppConfig = load_toml_or_default(&paths.config_file());
    let tabs: PersistedTabs = load_toml_or_default(&paths.tabs_file());

    let geo = &config.window_geometry;
    let launch = LaunchOptions {
        maximized: config.window_start_mode == WindowStartMode::AlwaysMaximized || geo.maximized,
        size: Size::new(geo.width.max(800.0), geo.height.max(500.0)),
        ui_font: Some(Box::leak(config.ui_font_family.clone().into_boxed_str())),
    };

    rc_ui_iced::run(
        BootConfig {
            config,
            paths,
            tabs,
            initial_left: cli.paths.first().cloned(),
            initial_right: cli.paths.get(1).cloned(),
            persist_enabled,
        },
        launch,
    )
}

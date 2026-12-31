#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use gpui::{
    px, size, App, AppContext, Bounds, Global, Point, TitlebarOptions, WindowBounds, WindowOptions,
};
use gpui_component::Root;
use rc_core::{
    load_toml_or_default, AppConfig, HotlistConfig, KeymapConfig, PersistedTabs, PortablePaths,
    WindowStartMode,
};
use rc_platform::{InstanceMessage, SingleInstanceGuard};
use rc_ui::RustCommanderWorkspace;

/// Keeps the background Tokio runtime and single-instance IPC socket alive for the entire process.
struct AppResources {
    _rt: tokio::runtime::Runtime,
    _guard: Option<SingleInstanceGuard>,
}

impl Global for AppResources {}

struct CliArgs {
    config_dir: Option<PathBuf>,
    new_window: bool,
    select: bool,
    new_tab: bool,
    paths: Vec<PathBuf>,
}

fn strip_wrapping_quotes(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(s)
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut config_dir = None;
    let mut new_window = false;
    let mut select = false;
    let mut new_tab = false;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        let lower = arg.to_ascii_lowercase();
        match arg.as_str() {
            "--config-dir" => {
                if let Some(p) = args.next() {
                    config_dir = Some(PathBuf::from(p));
                }
            }
            "--new-window" => new_window = true,
            "--select" | "-s" | "/S" | "/s" => select = true,
            "--new-tab" | "-t" | "/T" | "/t" => new_tab = true,
            "/O" | "/o" => {} // Single-instance is already the default behavior.
            _ if lower.starts_with("--select=") => {
                select = true;
                let rest = strip_wrapping_quotes(&arg["--select=".len()..]);
                if !rest.is_empty() {
                    paths.push(PathBuf::from(rest));
                }
            }
            _ if lower.starts_with("/select,") || lower.starts_with("/select=") => {
                select = true;
                let rest = strip_wrapping_quotes(&arg["/select,".len()..]);
                if !rest.is_empty() {
                    paths.push(PathBuf::from(rest));
                }
            }
            _ => {
                let cleaned = strip_wrapping_quotes(&arg);
                // Strip the `\.` sentinel added by Windows default_fm for drive roots (`C:\.`).
                let normalized = if let Some(base) = cleaned.strip_suffix(r"\.") {
                    if base.len() == 2 && base.as_bytes()[1] == b':' {
                        format!(r"{base}\")
                    } else {
                        base.to_string()
                    }
                } else {
                    cleaned.to_string()
                };
                if !normalized.is_empty() {
                    paths.push(PathBuf::from(normalized));
                }
            }
        }
    }
    CliArgs {
        config_dir,
        new_window,
        select,
        new_tab,
        paths,
    }
}

fn initial_window_bounds(config: &AppConfig, cx: &App) -> WindowBounds {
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
    let centered = Bounds::centered(None, size(px(w), px(h)), cx);

    let restore_bounds = if let (Some(x), Some(y)) = (geo.x, geo.y) {
        if !x.is_finite() || !y.is_finite() {
            centered
        } else {
            let candidate = Bounds::new(Point { x: px(x), y: px(y) }, size(px(w), px(h)));
            let visible = cx.displays().iter().any(|d| {
                let db = d.bounds();
                let dx0 = f32::from(db.origin.x);
                let dy0 = f32::from(db.origin.y);
                let dx1 = dx0 + f32::from(db.size.width);
                let dy1 = dy0 + f32::from(db.size.height);
                let overlap_x = (x + w).min(dx1) - x.max(dx0);
                let overlap_y = (y + h).min(dy1) - y.max(dy0);
                overlap_x >= 80.0 && overlap_y >= 60.0
            });
            if visible {
                candidate
            } else {
                centered
            }
        }
    } else {
        centered
    };

    if config.window_start_mode == WindowStartMode::AlwaysMaximized || geo.maximized {
        WindowBounds::Maximized(restore_bounds)
    } else {
        WindowBounds::Windowed(restore_bounds)
    }
}

fn init_portable_logging(paths: &PortablePaths) {
    let _ = paths.ensure_dirs();
    let log_file = paths.logs_dir.join("rustcommander.log");
    let panic_log = log_file.clone();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log)
        {
            let _ = writeln!(f, "PANIC: {info}");
        }
    }));

    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_file) {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::sync::Mutex::new(file))
            .with_ansi(false)
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt().try_init();
    }
}

fn main() {
    let cli = parse_args();
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let paths = PortablePaths::resolve(&exe_path, cli.config_dir).ensure_writable();
    init_portable_logging(&paths);

    // Single-instance enforcement unless `--new-window` is explicitly requested.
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
            Ok(None) => return, // Forwarded CLI paths to active window; exit cleanly.
            Err(e) => {
                tracing::warn!(error = %e, "single-instance IPC unavailable; disabling config persistence to avoid concurrent clobber");
                persist_enabled = false;
                None
            }
        }
    };

    let config: AppConfig = load_toml_or_default(&paths.config_file());
    let hotlist: HotlistConfig = load_toml_or_default(&paths.hotlist_file());
    let keymap: KeymapConfig = load_toml_or_default(&paths.keymap_file());
    let tabs: PersistedTabs = load_toml_or_default(&paths.tabs_file());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("rc-worker")
        .build()
        .expect("failed to start tokio runtime");
    let rt_handle = rt.handle().clone();

    let initial_left = cli.paths.first().cloned();
    let initial_right = cli.paths.get(1).cloned();
    let initial_select = cli.select;
    let incoming_rx = instance_guard.as_mut().and_then(|g| g.take_incoming());

    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .run(move |cx| {
            cx.set_global(AppResources {
                _rt: rt,
                _guard: instance_guard,
            });
            rc_ui::init_ui(cx);

            let paths_c = paths.clone();
            let config_c = config.clone();
            let hotlist_c = hotlist.clone();
            let keymap_c = keymap.clone();
            let tabs_c = tabs.clone();
            let left_c = initial_left.clone();
            let right_c = initial_right.clone();
            let rt_h = rt_handle.clone();

            let window_bounds = initial_window_bounds(&config_c, cx);
            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some("RustCommander".into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            };

            cx.spawn(async move |cx| {
                cx.open_window(options, move |window, cx| {
                    let view = cx.new(|cx| {
                        RustCommanderWorkspace::new(
                            config_c,
                            paths_c,
                            hotlist_c,
                            keymap_c,
                            tabs_c,
                            left_c,
                            right_c,
                            initial_select,
                            incoming_rx,
                            persist_enabled,
                            rt_h,
                            window,
                            cx,
                        )
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                })
                .await
                .expect("failed to open RustCommander window");
            })
            .detach();
        });
}

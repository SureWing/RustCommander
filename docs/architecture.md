# RustCommander Architecture

## 1. Crate Dependency DAG

Strict downward-only dependencies keep UI framework churn isolated from business logic and make 80%+ of the codebase unit-testable without a GPU or display server:

```text
rc-app (binary entry, CLI, portable logging, Windows manifest)
  └── rc-ui (GPUI 0.3.0 + gpui-component 1.2 views, custom virtual list, pointer state machine)
        ├── rc-core (dual-pane model, locked tabs, sort/filter, streaming transfer, search, TOML config, keymap, i18n)
        │     └── rc-vfs (VfsPath, FileEntry, FileSystem trait, LocalFs, VirtualListFs)
        └── rc-platform (drives, clipboard, trash, single-instance IPC, Everything IPC, Windows IContextMenu)
```

**Zero-GPUI invariant**: `rc-vfs`, `rc-core`, and `rc-platform` MUST NEVER depend on `gpui`, `gpui_platform`, or `gpui-component`.

## 2. Async I/O & Non-Blocking UI Thread

- All filesystem listing, stat, folder-size calculation, drive enumeration, recursive search, and streaming file transfers run on a background `tokio` runtime.
- Directory changes are monitored via `notify` with 150ms per-path debouncing.
- `rc-ui` communicates with background workers exclusively via bounded/unbounded `flume` channels and updates GPUI entities only when snapshots arrive. Offline NAS shares or slow cloud drives cannot freeze the window.

## 3. Pointer State Machine & DOpus/XYplorer Hit-Testing

Inside `rc-ui::pane_view`, each pane owns a dedicated pointer state machine resolving conflicts between left-drag file transfer, marquee box selection, right-drag menu, and empty-space double-click up:

- `LeftDown(name+icon)` + move > 5px → drag effective selection (`Copy` across panes by default, `Shift` = `Move`; `Move` into same-pane subfolder by default, `Ctrl` = `Copy`).
- `LeftDown(empty space)` + move > 5px → marquee box selection.
- `RightDown` + move > 6px → right-drag action menu (`Copy` / `Move` / `Create Shortcut` / `Cancel`); release without drag opens built-in context menu (`Shift+RightClick` or submenu opens Windows native Shell `IContextMenu`).
- `HitTestMode::NameOnly` (default): only icon + filename text selects/opens rows; double-clicking trailing empty columns or bottom overscroll padding navigates up to parent directory.
- Drop targets: opposite pane empty space, subfolder row (hover highlight), any pane's tab header (including locked tabs without switching away), breadcrumb segments.

## 4. Chunked Streaming Transfer Engine

`rc-core::transfer::TransferEngine` avoids `std::fs::copy` so large files support live progress, pause/resume, and clean cancellation:

- 1 MB chunked buffered streaming into `.rc_part_<uuid>` temporary file, followed by `sync_all`, mtime preservation (`filetime`), and atomic rename into final destination.
- Cancellation or error removes the partial temp file without corrupting an existing target file.
- Same-volume `Move` attempts O(1) `std::fs::rename` first before falling back to stream-copy + remove.
- Guards: self-containment cycle check (`src` cannot be copied/moved inside itself), symlink/junction non-following during recursion, cloud placeholder detection (`FILE_ATTRIBUTE_OFFLINE` / `RECALL_ON_DATA_ACCESS`) during folder size calculation.
- Conflicts emit `ConflictInfo` (size + mtime) over a request/response channel supporting `Overwrite`, `Skip`, `AutoRename`, `OverwriteIfNewer`, `Cancel`, and `apply_to_all`.

## 5. Pure Portable Storage & Single Instance

- `PortablePaths::resolve` stores all config in `<exe_dir>/config/` (`config.toml`, `tabs.toml`, `hotlist.toml`, `keymap.toml`) and rolling logs in `<exe_dir>/logs/`. On macOS `.app` bundles, it resolves to the directory containing the `.app`. Supports `--config-dir <path>`.
- Every TOML write uses atomic write: serialize → write `.tmp` → `sync_all` → backup existing file to `.bak` → rename `.tmp` to target. Reads fall back to `.bak` if the main file is corrupt or empty.
- Single-instance enforcement (`interprocess` local socket keyed by hash of config dir) forwards CLI paths to the active instance. `--new-window` starts a secondary window without overwriting primary persisted state.

## 6. Windows-Specific Subsystems

- **Long paths & DPI**: `assets/app.manifest` enables `longPathAware` and Per-Monitor DPI v2; `rc-vfs::local::normalize_long_path` adds `\\?\` / `\\?\UNC\` prefixes for paths >= 240 chars.
- **Everything IPC**: `rc-platform::everything` probes both `EVERYTHING_TASKBAR_NOTIFICATION` (1.4) and `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` (1.5a) with a 300ms timeout and zero DLL dependencies, falling back transparently to `rc-core::search::BuiltinSearchEngine`.
- **Native Shell Context Menu**: `rc-platform::win_shell` isolates `IShellFolder::GetUIObjectOf` + `IContextMenu2/3` + `TrackPopupMenuEx` on a dedicated hidden STA message-only window so third-party extensions (7-Zip, Git, VS Code) never destabilize the GPUI event loop.

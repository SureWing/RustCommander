# RustCommander MVP Specification

## Core Product Contract

- **License**: `MIT OR Apache-2.0`, clean-room Rust implementation.
- **Platforms**: Windows (primary), Linux, macOS.
- **UI Stack**: `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `gpui-component = "1.2"`.
- **Visuals & Language**: Modern high-density Dark & Light themes (configurable font/row height); Simplified Chinese (default) + English i18n.
- **Storage**: Pure portable mode (`<exe_dir>/config/*.toml`, `<exe_dir>/logs/`), atomic writes + `.bak` recovery.
- **Instance Policy**: Single-instance by default (forwards CLI paths to active window); `--new-window` allows secondary windows.

## Dual-Pane & Tab Behaviors

- Default split: left/right (`Vertical`), toggleable to top/bottom (`Horizontal`) or single pane (`Single`).
- **Drag-and-Drop**:
  - Cross-pane left-drag → **Copy** (`Shift` → Move).
  - Same-pane left-drag onto subfolder → **Move** (`Ctrl` → Copy).
  - Right-drag (>6px) → context menu (`Copy`, `Move`, `Shortcut`, `Cancel`).
  - External OS file drop-in via GPUI `FileDropEvent`; system file clipboard (`Ctrl+C/X/V`).
- **TC Dual-Mode Locked Tabs**:
  - `Unlocked`: normal navigation, closeable (`Ctrl+Shift+T` reopens closed tabs).
  - `Locked`: clicking a subfolder opens a new tab; locked tab never leaves `locked_root`; close-protected.
  - `LockedAllowDirChange`: allows browsing subfolders; clicking active tab header or pressing reset hotkey snaps back to `locked_root`; resets to `locked_root` on app restart; close-protected.
  - Custom alias and color badge per tab.

## File List & Navigation

- High-density virtual-scrolling Details List (100k+ entries).
- Separate or combined extension column toggle; resizable columns; natural numeric + Chinese pinyin sort.
- `HitTestMode::NameOnly` (default): click/double-click icon+name only; double-click trailing empty columns or bottom overscroll area to navigate up. Configurable `HitTestMode::FullRow`.
- Classic `..` parent row, `Backspace`, and mouse Back/Forward side buttons.
- **Smart cursor restore**: navigating up from `A/B/C` restores cursor and scroll onto `C`.
- **Cursor vs. Selection separation**: arrow keys move cursor; `Space` toggles selection and computes folder size asynchronously (skipping symlinks and cloud placeholders).
- Inline `F2` rename selects stem only (second `F2` toggles full filename).
- `Ctrl+H` toggles hidden/system files; `F7` new folder; `Shift+F4` new empty file.
- Same-directory `Ctrl+C` + `Ctrl+V` creates `name - 副本.ext` / `name - Copy.ext` without conflict dialog.

## Efficiency Features in MVP

- **Quick Filter**: inline bottom bar supporting case-insensitive substring, fuzzy subsequence, Chinese full pinyin, and pinyin initials (`wj` → `文件`). `Ctrl+F` or `/` focuses input for Chinese IME; `Esc` clears.
- **Directory Hotlist (`Ctrl+D`)** + top Drive Bar + clickable Breadcrumb / editable Address Bar + collapsible Left Sidebar.
- **Context Menu**: built-in fast cross-platform menu + Windows native Shell `IContextMenu2/3` submenu / `Shift+RightClick`.
- **Global Search**: multi-threaded filename + optional content grep (`ignore`), Enter to jump, **Feed to Listbox** (`VirtualListFs`), plus Windows Everything 1.4/1.5a IPC auto-probe with automatic fallback.
- **Transfer Queue**: pause/resume/cancel, progress & speed, comparison conflict modal (`Overwrite`, `Skip`, `AutoRename`, `OverwriteIfNewer`, `Cancel`, `Apply to all`), Trash default delete + `Shift+Del` permanent delete.

<p align="center">
  <img src="crates/rc-app/resources/icons/rust-commander-256.png" width="112" height="112" alt="RustCommander Icon" />
</p>

# RustCommander

A cross-platform dual-pane file manager written from scratch in **Rust + GPUI**, inspired by **Total Commander**, **Directory Opus**, and **XYplorer** (author: **SureWing**, dual-licensed `MIT OR Apache-2.0`).

跨平台双面板文件管理器，采用 **Rust + GPUI** 从零独立实现，融合 **Total Commander**、**Directory Opus** 与 **XYplorer** 的高频效率交互（作者：**SureWing**，`MIT OR Apache-2.0` 双协议）。

- **GitHub**: [https://github.com/SureWing/RustCommander](https://github.com/SureWing/RustCommander)
- **Releases / 下载**: [https://github.com/SureWing/RustCommander/releases/latest](https://github.com/SureWing/RustCommander/releases/latest)

## Highlights / 核心特性

- **Dual-Pane Efficiency / 高效双面板**：默认左右双面板（可切换上下分屏或单面板）；跨面板左键拖拽默认**复制**（`Shift` 改移动），同面板拖入子文件夹默认**移动**（`Ctrl` 改复制），右键拖拽弹出选择菜单。
- **TC Dual-Mode Locked Tabs / TC 双模式锁定标签**：支持纯锁定（点子目录开新标签）与锁定但允许切换目录（点标签头一键返回根目录，重启自动复位），支持别名、颜色标识与防误关。
- **Flexible Hit-Test & Double-Click Up / 整行点击与空白区双击返回上级**：默认整行点击/双击操作文件与文件夹，空白区域双击返回上级目录（也可在设置中切换为 DOpus / XYplorer 风格的「仅点文件名文字」模式）；支持智能光标回溯与自动滚动跟随。
- **Async Streaming Transfer / 异步流式传输队列**：1MB 分块传输、暂停/恢复/取消、进度与速率、对比式冲突弹窗（全部应用）、同卷 `rename` 快路径、循环检测、临时文件原子替换、默认进回收站。
- **Search & Quick Filter / 即打即搜与全局搜索**：当前目录拼音/首字母模糊筛选；全平台多线程文件名+内容搜索 + **Feed to Listbox** 虚拟视图；Windows 自动探测 Everything 1.4/1.5a（纯 Rust IPC，零 DLL）。
- **Pure Portable & Single-Instance / 纯便携与单实例**：所有配置、锁定标签、收藏夹与滚动日志保存在 `<exe_dir>/config/` 与 `<exe_dir>/logs/`（支持 `--config-dir` 与 `--new-window`），原子写入 + `.bak` 自动备份。

## Workspace Layout / 工程结构

- `crates/rc-vfs` — Virtual filesystem traits, `LocalFs`, `VirtualListFs` (zero GPUI)
- `crates/rc-core` — Dual-pane model, locked tabs, natural+pinyin sort/filter, streaming transfer, search, portable TOML, i18n, keymap (zero GPUI)
- `crates/rc-platform` — Drives, system clipboard, Trash, single-instance IPC, Windows Everything IPC & `IContextMenu2/3` shell menu (zero GPUI)
- `crates/rc-ui` — GPUI `0.3.0` + `gpui-component` `1.2` views, custom virtual list, pointer state machine, themes
- `crates/rc-app` — Thin binary entry point, CLI, portable logger, Windows manifest

## Docs / 文档

- [Architecture / 架构设计](docs/architecture.md)
- [MVP Specification / MVP 规格](docs/mvp-spec.md)
- [Roadmap / 路线图](docs/roadmap.md)

## Build & Test / 构建与测试

```bash
cargo test -p rc-vfs -p rc-core -p rc-platform
cargo clippy -p rc-vfs -p rc-core -p rc-platform --all-targets -- -D warnings
cargo build --release -p rc-app
```

## Listary Integration (Windows) / Listary 命令行定位

In **Listary Options → General → Open Folder With → Custom**, point **Path** to `rust-commander.exe` and configure:

- **Open folder**: `"%1"` (or `--new-tab "%1"` / `/T "%1"`)
- **Select & focus file**: `--select "%1"` (also accepts `/S "%1"` and `/select,"%1"`)

Windows/Linux/macOS portable builds are produced by [GitHub Actions](.github/workflows/ci.yml).

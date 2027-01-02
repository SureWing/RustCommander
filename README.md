<p align="center">
  <img src="crates/rc-app/resources/icons/rust-commander-256.png" width="96" height="96" alt="RustCommander Icon" />
</p>

<h1 align="center">RustCommander</h1>

<p align="center">
  融合 <strong>Total Commander</strong>、<strong>Directory Opus</strong> 与 <strong>XYplorer</strong> 效率交互的跨平台多面板文件管理器<br/>
  A fast, cross-platform multi-pane file manager built with <strong>Rust + GPUI</strong>
</p>

<p align="center">
  <a href="https://github.com/SureWing/RustCommander/releases/latest">
    <img src="https://img.shields.io/github/v/release/SureWing/RustCommander?label=Release" alt="Latest Release" />
  </a>
  <a href="https://github.com/SureWing/RustCommander/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/SureWing/RustCommander/ci.yml?label=CI" alt="CI Status" />
  </a>
  <img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg" alt="License" />
  <img src="https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Platform" />
</p>

---

**RustCommander** 使用 **Rust + GPUI** 从零实现，主打原生级字体锐度、低内存占用、灵活的多面板分屏、Total Commander 风格锁定标签、跨面板拖拽与毫秒级文件搜索，支持 Windows / macOS / Linux 三端纯便携运行。

## 下载安装

前往 [Releases 最新版本](https://github.com/SureWing/RustCommander/releases/latest) 下载：

| 平台 | 文件 | 说明 |
| :--- | :--- | :--- |
| **Windows (x86_64)** | `RustCommander-windows-x86_64-portable.zip` | 解压即用便携版 |
| **macOS Universal** | `RustCommander-macos-universal.dmg` | 同时支持 Apple Silicon 与 Intel |
| **macOS Universal** | `RustCommander-macos-universal-portable.zip` | 便携版 `.app` |
| **Linux (x86_64)** | `RustCommander-linux-x86_64-portable.tar.gz` | Wayland / X11 便携版 |

> **macOS 首次打开提示**：若提示无法验证开发者或文件已损坏，请在终端执行 `xattr -cr /Applications/RustCommander.app`。

## 核心特性

- **1 / 2 / 3 / 4 多面板分屏**：内置 **左右双栏、上下分屏、上 2 下 1、上 1 下 2、2×2 四宫格** 五种预设与 **临时最大化**，每条分隔条独立拖动并自动记忆比例，缩屏时隐藏面板的标签自动休眠保留。
- **TC 风格锁定标签**：支持「纯锁定」与「锁定但允许切换目录」两种模式，自适应宽度、多行折行、别名颜色标识、跨面板拖拽标签与误关恢复。
- **高效文件操作与拖放**：跨面板默认复制（`Shift` 移动）、同面板拖入文件夹默认移动（`Ctrl` 复制）、右键拖放菜单、空白处双击返回上级、左键框选与系统剪贴板互通。
- **毫秒级搜索与拼音筛选**：`Ctrl/⌘ + F` 接入 **Windows Everything / macOS Spotlight / Linux plocate** 索引加速；面板内直接打字即可中文拼音即时筛选；支持文件内容搜索与发送到面板。
- **异步传输与常用工具**：1MB 分块流式复制/移动队列（暂停/继续/取消/冲突对比）、回收站安全删除、ZIP 压缩解压进度条、目录大小统计、独立 8 列自定义与原生文件图标。
- **纯便携与原生体验**：默认将配置与日志保存在同级 `config/`、`logs/`（只读目录自动降级至系统数据目录）；支持深浅色主题、中英文切换、自定义字体、启动最大化记忆与单实例 CLI（`--select`、`--new-tab` 等，兼容 Listary）。

## 常用快捷键

软件内按 **`F1`** 查看完整快捷键速查（macOS 下以 `⌘` 替代 `Ctrl`）：

| 快捷键 | 功能 |
| :--- | :--- |
| `Tab` / `Shift+Tab` | 切换面板焦点（`Ctrl+1–4` 直达对应面板） |
| `Ctrl+Shift+M` | 最大化当前面板 / 还原分屏 |
| `F5` / `F6` | 复制 / 移动到目标面板 |
| `F2` / `F7` / `Del` | 重命名 / 新建文件夹 / 删除到回收站 |
| `Space` / `Ctrl+A` | 勾选并下移 / 全选 |
| `Ctrl+F` / `Ctrl+Shift+F` | 快速定位 / 高级与内容搜索 |
| `Ctrl+U` / `Ctrl+=` | 交换面板 / 同步目标面板路径 |
| `Ctrl+T` / `W` / `Shift+T` | 新建 / 关闭 / 恢复误关标签 |
| `Ctrl+,` / `F1` | 设置 / 关于与快捷键 |

## 开发与构建

```bash
cargo test -p rc-vfs -p rc-core -p rc-platform
cargo clippy -p rc-vfs -p rc-core -p rc-platform --all-targets -- -D warnings
cargo build --release -p rc-app
```

Linux 下需安装 `libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libwayland-dev`、`libxcb1-dev`、`libxcb-render0-dev`、`libxcb-shape0-dev`、`libxcb-xfixes0-dev`、`libfontconfig1-dev`、`libfreetype6-dev`、`libasound2-dev` 与 `pkg-config`。

更多设计细节见：[架构设计](docs/architecture.md) · [多面板分屏设计](docs/multi-pane-design.md) · [MVP 规格](docs/mvp-spec.md) · [路线图](docs/roadmap.md)。

## 开源协议

由 [SureWing](https://github.com/SureWing) 维护，采用 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双协议开源。

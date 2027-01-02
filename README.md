<p align="center">
  <img src="crates/rc-app/resources/icons/rust-commander-256.png" width="112" height="112" alt="RustCommander Icon" />
</p>

<h1 align="center">RustCommander</h1>

<p align="center">
  融合 <strong>Total Commander</strong>、<strong>Directory Opus</strong> 与 <strong>XYplorer</strong> 高频效率交互的跨平台双面板文件管理器<br/>
  A fast, cross-platform dual-pane file manager built from scratch in <strong>Rust + GPUI</strong>
</p>

<p align="center">
  <a href="https://github.com/SureWing/RustCommander/releases/latest">
    <img src="https://img.shields.io/github/v/release/SureWing/RustCommander?label=Release" alt="Latest Release" />
  </a>
  <a href="https://github.com/SureWing/RustCommander/actions/workflows/ci.yml">
    <img src="https://github.com/SureWing/RustCommander/actions/workflows/ci.yml/badge.svg" alt="CI Status" />
  </a>
  <img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg" alt="License" />
  <img src="https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Platform" />
</p>

<p align="center">
  <strong>作者 / Author：</strong><a href="https://github.com/SureWing">SureWing</a> &nbsp;·&nbsp;
  <a href="https://github.com/SureWing/RustCommander">GitHub 仓库</a> &nbsp;·&nbsp;
  <a href="https://github.com/SureWing/RustCommander/releases/latest">下载最新版本</a>
</p>

---

**RustCommander** 使用 **Rust + GPUI** 从零独立实现，主打双面板高速文件操作、TC 经典双模式锁定标签、可视化拖拽反馈、中文拼音筛选、全平台内容搜索与纯便携零污染配置。默认启动即最大化，并自动记住上次窗口大小、位置与分屏比例。

## 下载与安装 / Download & Install

前往 [**Releases 最新版本页**](https://github.com/SureWing/RustCommander/releases/latest) 下载对应平台的构建包：

| 平台 | 文件名 | 形态说明 |
| :--- | :--- | :--- |
| **Windows (x86_64)** | `RustCommander-windows-x86_64-portable.zip` | 解压即用便携版，内置高清图标与原生 Shell 调用 |
| **macOS Universal** | `RustCommander-macos-universal.dmg` | 同时支持 Apple Silicon 与 Intel Mac，拖入 Applications 即可 |
| **macOS Universal** | `RustCommander-macos-universal-portable.zip` | 便携版 `.app`（支持与可执行同级保存配置） |
| **Linux (x86_64)** | `RustCommander-linux-x86_64-portable.tar.gz` | Wayland / X11 便携版，附带 `.desktop` 与图标 |

> **macOS 首次打开提示**：当前发布包使用 ad-hoc 本地签名（尚未经过 Apple Developer 公证）。若系统提示无法验证开发者或已损坏，请在终端执行：
>
> ```bash
> xattr -cr /Applications/RustCommander.app
> ```
>
> 若从只读 `.dmg` 或无写入权限的目录直接启动，配置与日志会自动降级保存至系统用户数据目录（`~/Library/Application Support/RustCommander` / `%APPDATA%\RustCommander` / `~/.config/rust-commander`）。

---

## 核心功能介绍 / Features

### 1. 多面板分屏（1 / 2 / 3 / 4 屏）与窗口记忆
- 基于递归二叉分割树，提供 **5 种预设布局**：**左右双栏**（默认）、**上下分屏**、**上 2 下 1**、**上 1 下 2** 与 **2×2 四宫格**，以及 **临时最大化当前面板**（`Ctrl/⌘ + Shift + M`，不破坏原分屏树，标题栏内置「还原分屏」按钮）。
- 工具栏「**分屏**」浮层菜单带缩略框图一键切换；设置页「交互与列表」同步提供全部预设。
- 每条分隔条均支持 **独立拖动调整比例**（按预设分别自动记忆），**双击分隔条** 仅复位该条为 `50:50`。
- 3 / 4 屏下显示 `#1–#4` 槽位徽章与 `→` 目标指示；`F5` / `F6` / `Ctrl/⌘ + U` / `Ctrl/⌘ + =` 自动指向最近活动面板（`last_active`）；缩小布局时多余面板标签自动休眠保留，切回后完好恢复。
- `Ctrl/⌘ + 1–4` 快速聚焦面板，`Tab` / `Shift + Tab` 按顺序轮转面板；旧版 `config.toml` 与 `tabs.toml` 启动时自动无损迁移。
- **首次启动默认最大化**，后续自动记住窗口大小、位置与最大化状态（已修复 macOS 下 `zoom:` 切换闪回与窗口状态误存）；可在「设置 → 交互与列表 → 启动窗口」切换为「每次启动总是最大化」。

### 2. Total Commander 风格自适应 / 锁定标签
右键任意标签即可配置锁定模式、自定义别名与颜色标识圆点，未锁定标签在数量大于 1 时显示 `×` 关闭按钮，支持 **鼠标左右拖动调整标签顺序**、`Ctrl/⌘ + Tab` 循环切换与 `Ctrl/⌘ + Shift + T` 恢复误关标签：

- **TC 风格自适应宽度（默认）**：1 个标签占满整个面板宽度，2 个各占 1/2，3 个各占 1/3……右侧固定保留 `+` 按钮；设置中也可切换为 **固定像素宽度（90–320px）** 或 **紧凑贴合文字**。
- **自动多行折行（默认开启）**：标签过多时自动换行展示，不会把锁定标签裁切隐藏；深色/浅色主题均采用高对比度标签配色（激活面板选中标签带顶部 `2.5px` 强调色细线，浅色为柔和蓝底、深色为深蓝灰底），一眼分清左右焦点。
- **跨面板拖动标签**：支持将标签拖到对侧面板任意标签或标签栏空白区，松手弹出 **「移动 / 复制」** 选择菜单（锁定标签只要源面板超过 1 个也可移动，仅剩 1 个时提示不可移动；按住 `Ctrl`/`⌘` 拖放直接复制，按住 `Shift` 拖放直接移动）；右键关闭或中键关闭已锁定标签时会弹出二次确认提示。

| 模式 | 图标 | 行为 |
| :--- | :--- | :--- |
| **锁定（纯锁定）** | 琥珀色实心锁 | 完全固定在根目录；进入子目录或返回上级时自动在新标签页打开，保护不被关闭 |
| **锁定（允许切换目录）** | 蓝色开锁 | 可在当前标签内自由浏览子目录；**点击标签头（无论是否已激活）或重启程序时，自动回到锁定根目录** |

- 支持 **复制标签**、**关闭其他标签** 与 **关闭右侧标签**（批量关闭操作会自动跳过并保护所有锁定标签）。
- 自定义别名与颜色圆点互不冲突，颜色弹窗内置明确的「无」按钮可随时清除颜色。

### 3. 可视化拖拽与多端交互
- **跨面板左键拖拽**：默认 **复制**（按住 `Shift` 动态改为 **移动**）。
- **同面板拖入子文件夹 / `..` / 面包屑 / 标签头**：默认 **移动**（按住 `Ctrl` 动态改为 **复制**）。
- **右键拖拽**：弹出菜单自由选择复制或移动。
- **外部文件拖入与左键框选**：支持从系统文件管理器直接拖入当前面板复制；支持仿 Windows 资源管理器的 **左键框选（橡皮筋矩形）**——在空白区或未选中行右侧空白区按住左键拖动即可框选（靠近上下边缘自动滚动，按住 `Ctrl`/`⌘` 叠加/切换选区），按住图标/文件名或已选中行拖动则触发文件拖放。
- **实时三层提示**：悬停目标文件夹呈现 2px 彩色线框 + 底色高亮 + 内联 **`+ 复制到此` / `→ 移动到此`** 徽标 + 跟随鼠标的动态操作卡片（拖拽中途按住/松开 `Shift` 或 `Ctrl` 实时刷新）；自动阻止将文件夹拖入自身或子目录。

### 4. 便捷导航、点击模式与信息栏
- **空白区双击返回上级**：支持一直返回到「**此电脑 / This PC**」盘符选择页（含可用空间/总容量/盘符类型）；退出子目录时自动将光标回溯到原文件夹并滚动入视野。
- **导航与列表细节**：面包屑左侧提供 **后退 `←` / 前进 `→` / 上级 `↑`** 按钮，支持鼠标侧键前进/后退；深层路径自动折叠中间段为可点击的 `…`（始终保证当前目录完整可见），右侧附带 **一键复制路径** 图标；列表配备 **常显可拖动垂直滚动条**、超长文件名省略防挤列与列头排序箭头（`↑` / `↓`）；顶部工具栏「**目录大小**」（`Alt + Shift + Enter`）或右键菜单「计算此文件夹大小」会弹出独立统计窗口，实时显示选中项（或光标目录）的总大小、精确字节数、文件数与子文件夹数，支持取消与重新计算。
- **按面板独立的 8 列自定义、拖动列宽与拖序**：左/右面板各自独立保存显示列、列顺序与列宽（旧版全局配置启动时自动迁移到两侧）；右键任意列标题栏（或在设置中针对当前激活面板）可自由勾选展示 **扩展名 / 大小 / 修改时间 / 创建时间 / 访问时间 / 类型 / 属性或权限 / 所在目录**（重新勾选追加到末尾，不打乱自定义顺序）；拖动列头分隔线可仅调整该面板对应列宽度并自动记忆（**双击分隔线** 恢复默认宽度）；按住非「名称」列头左右拖动即可调换列顺序。
- **右上角智能多关键词筛选框（按标签独立）**：盘符栏最右侧常驻实时筛选框，支持 **空格分词多关键词 AND 匹配（不限顺序）**，覆盖文件与文件夹的原文、全拼及拼音首字母；筛选状态按**单个标签页**独立保留（切到其他标签不受影响，切回原标签继续保留筛选，不跨重启持久化），右侧实时显示命中数 `X/Y`。
- **智能一键复制路径**：顶部工具栏新增「**复制路径**」按钮——未选中具体项时复制当前激活面板目录路径，选中文件/文件夹时复制所选项目的完整路径（多选换行分隔）。
- **原生文件图标、压缩解压进度条与系统右键菜单**：列表默认异步提取并缓存系统原生文件/文件夹图标（Windows `SHGetFileInfoW`、macOS AppKit、Linux XDG 图标主题，可在设置中切换回内置图标）；文件/文件夹右键支持 **打包压缩为 ZIP** 及 **解压到当前/同名文件夹**（底部状态栏实时显示进度条、文件数、百分比与取消按钮，取消自动清理半成品 `.zip`，完成后弹出 3 秒自动消失的右下角 Toast 并自动选中生成的 `.zip` 或解压目录）；Windows 右键菜单 **「发送到」** 直接读取 `%APPDATA%\Microsoft\Windows\SendTo` 弹出应用内二级菜单（含「压缩文件夹」复用内置 ZIP、「桌面快捷方式」、应用快捷方式与「打开 SendTo 文件夹」），并保留 **「更多选项（系统菜单）」**（或 **`Shift + 右键`** 直弹 `IContextMenu3`）；右键「属性」或按 **`Alt + Enter`** 弹出原生属性窗；靠下位置的右键菜单自动**向上翻转展开**。
- **高反差选中与剪切提示**：激活面板选中行采用高对比度蓝底白字高亮（鼠标悬停不遮挡选中色），对侧非激活面板保留柔和选中底色；`Ctrl/⌘ + X` 剪切的项目以半透明显示，粘贴完成后自动恢复。
- **本地时区、窄窗口适配与状态栏**：修改时间严格按系统**本地时区**显示；顶部工具栏与盘符栏支持窄窗口自动折行，不裁切按钮；底部状态栏实时汇总「已选 X / Y 项（总大小）」及当前盘符「可用 / 总容量」。
- **居中可拖动弹窗**：`Ctrl/⌘ + F` 快速定位、全局搜索、设置、收藏夹、删除确认、关于等弹窗统一支持居中弹出、标题栏按住拖动与双击重新居中。
- **三种独立右键菜单**：针对 **文件/文件夹**（含双面板 F5/F6、在新标签或另一面板打开、复制路径、打开终端、系统定位，Windows 支持原生属性弹窗）、**空白区域**（含新建、粘贴、刷新、隐藏开关、内联排序胶囊、加入收藏夹）和 **标签页**，均采用无遮罩浮动菜单。
- **跨平台系统剪贴板**：Windows `CF_HDROP`、macOS `NSPasteboard`（与 Finder 互通多文件复制/剪切/粘贴）、Linux 剪贴板。

### 5. 异步流式传输队列与安全删除
- 后台多线程 **1MB 分块流式传输**，支持进度百分比、**当前文件名与 `已完成/总文件数`**、实时速率、**暂停 / 继续 / 取消**，连续发起多笔传输会自动 **排队执行** 并显示待处理任务数。
- 同卷移动走 `rename` 快路径；写入采用临时文件原子替换；遇到同名冲突弹出对比对话框（覆盖 / 跳过 / 自动重命名 / 仅覆盖较旧 / 取消，支持「全部应用」）。
- 默认删除移入系统 **回收站 / 废纸篓**，并 **默认弹出二次确认对话框**（可在设置中关闭）；按 `Shift + Del`（macOS `Shift + ⌘⌫`）或右键「永久删除」时始终强制弹出红色高危确认框，防止误删。

### 6. 跨目录秒搜定位窗（`Ctrl/⌘ + F`）、即打即搜与全局内容搜索
- **跨目录秒搜定位窗（`Ctrl/⌘ + F` / 顶部「快速定位」）**：类 Spotlight / Listary 6 的顶部居中命令面板，边打字边实时检索（当前目录拼音结果 0ms 即时出现）：
  - **未输入时**：自动展示 **常用收藏夹 + 最近搜索记录**，不打字也能 `↑↓` 回车直达。
  - **默认全盘秒搜**：当前目录树内的命中自动置顶并打上「当前目录」标签；按 **`Tab`** 循环切换 `全盘 → 当前目录 → 当前盘符 / 主目录`。
  - **直达快捷键**：`Enter` 打开（进入目录 / 默认程序打开文件）、`Ctrl/⌘ + Enter` 定位到所在目录并高亮选中、`Shift + Enter` 新标签打开/定位、`Alt + Enter` 另一面板打开/定位。
  - **Listary 风格 `→` 右侧动作栏**：光标在搜索框末尾按 **`→`**（或**右键**任意结果行）在右侧滑出 7 项编号操作（打开 / 定位到所在目录 / 新标签打开或定位 / 另一面板打开或定位 / 复制路径 / 打开终端 / 系统管理器显示），支持 `↑↓ + Enter` 或数字键 **`1`–`7`** 秒选，按 **`←`** 返回搜索结果不丢搜索词。
- **三端原生索引加速**：
  - **Windows**：纯 Rust 实现真正的 **Everything IPC**（`WM_COPYDATA` QUERY2W / QUERY1W，自动探测 Everything 1.5a / 1.4 / 自定义实例，零 DLL 依赖）；未运行 Everything 时顶部徽标温和提示并自动降级为内置多线程搜索。
  - **macOS**：直接接入系统原生 **Spotlight（`mdfind`）** 索引，毫秒级跨目录/全盘定位。
  - **Linux**：自动探测 `plocate` / `locate` 索引，不可用时无缝降级为内置多线程搜索。
- **当前目录即时筛选**：在文件面板内**直接打字**（或按 `/`），按文件名、中文、全拼或拼音首字母实时筛选当前文件夹，`Esc` 一键清空。
- **自然数 + 拼音排序**：支持 `file2` 排在 `file10` 前，以及中文按拼音自然排序。
- **高级 / 内容搜索（`Ctrl/⌘ + Shift + F`）**：
  - 纯文件名搜索同步复用 Everything / Spotlight / plocate 索引加速；
  - 支持中文 IME 输入、通配符（`*.pdf`）、正则表达式、大小写选项及 UTF-8 文本内容搜索（单文件 ≤ 20 MB，附带命中行号与预览）；
  - 结果支持单击定位、双击打开，以及 **发送到面板（Feed to Listbox）** 虚拟列表视图。

### 7. 偏好设置、主题字体与纯便携模式
- **外观、字体与默认文件管理器**：暗色 / 亮色主题、简体中文 / English 实时切换；可分别自定义**菜单界面字体/字号**、**文件列表字体/字号**、**列表行高**及是否启用**系统原生文件图标**；在「设置 → 工具与集成」提供**用户级默认文件夹关联**（一键启用 / 一键恢复系统默认，不替换 `explorer.exe` 外壳）。
- **收藏夹与侧边栏**：支持常用目录收藏、快速跳转、删除条目与可选左侧驱动器/收藏栏。
- **关于与快捷键速查（`F1`）**：随时查看版本号、作者信息、GitHub 仓库/下载链接与精简快捷键列表。
- **纯便携与单实例**：配置（`config.toml`、`tabs.toml`、`hotlist.toml`）与日志默认保存在 `<exe_dir>/config/` 与 `<exe_dir>/logs/`，采用临时文件写入 + `.bak` 自动备份恢复；默认单实例运行（macOS 使用受管 `$TMPDIR` Unix socket 自动清理残留，彻底避免 `EADDRINUSE` 导致持久化失效），支持 `--config-dir` 与 `--new-window`。

---

## 顶部工具栏按钮说明 / Toolbar Glossary

为了让工具栏紧凑不占空间，部分开关使用了两字简称，含义如下：

| 按钮 | 开关作用 |
| :--- | :--- |
| **侧栏** | 显示 / 隐藏左侧的「驱动器 + 常用目录收藏夹」侧边栏 |
| **收藏夹** | 弹出常用目录快速跳转与管理窗口（`Ctrl/⌘ + D`） |
| **快速定位** | 打开跨目录秒搜定位命令面板（`Ctrl/⌘ + F`，支持 `→` 右侧动作栏） |
| **搜索** | 打开高级搜索 / 文件内容搜索窗口（`Ctrl/⌘ + Shift + F`） |
| **目录大小** | 弹出独立窗口计算当前选中项（或光标所在目录）的总大小、文件数与子文件夹数（`Alt + Shift + Enter`） |
| **复制路径** | 未选中时复制当前面板目录路径；选中具体项时复制选中文件/文件夹的完整路径 |
| **隐藏** | 显示 / 隐藏系统隐藏文件与 dotfiles（`Ctrl/⌘ + H`） |
| **扩展名分列** | 切换 **扩展名显示方式**：亮起 = **扩展名独立成列**（Name 与 Ext 分开显示，方便按后缀对齐查看）；关闭 = **合并到文件名**（如 `report.pdf` 完整显示在名称列） |
| **仅点文件名** | 切换 **点击命中范围与双击返回规则**：关闭（默认推荐）= **整行点击模式**（单击/双击整行任意位置操作文件，仅真正的空白区双击返回上级）；亮起 = **仅点文件名文字模式**（DOpus / XYplorer 风格：必须点到图标/文件名文字才算选中或打开，**双击该行右侧空白处也能返回上级**） |
| **分屏** | 打开分屏预设浮层菜单（`左右双栏` / `上下分屏` / `上 2 下 1` / `上 1 下 2` / `四宫格 2×2` / `最大化或还原当前面板`） |
| **主题** | 切换 `暗色` / `亮色` 主题 |
| **中/EN** | 切换 `简体中文` / `English` 界面语言 |
| **设置** | 打开偏好设置窗口（`Ctrl/⌘ + ,`） |
| **关于** | 查看项目信息、作者、GitHub 下载链接与 `F1` 核心快捷键速查 |

---

## 核心快捷键速查 / Shortcuts

（软件内按 **`F1`** 可随时打开速查表；macOS 下以 `⌘` 替代 `Ctrl`）

| 分类 | 快捷键 | 功能 |
| :--- | :--- | :--- |
| **文件操作** | `F2` | 重命名（弹窗内再按 `F2` 切换选中主文件名 / 全名） |
| | `F5` / `F6` | 复制 / 移动到另一面板 |
| | `F7` / `Shift+F4` | 新建文件夹 / 新建空白文件 |
| | `Alt+Enter` | 查看文件/文件夹属性（Windows 原生 / macOS 简介 / Linux 内置） |
| | `Del`（macOS `⌘⌫`） | 移入回收站（加 `Shift` 永久删除，带确认弹窗） |
| | `Ctrl+C / X / V` | 系统剪贴板 复制 / 剪切 / 粘贴 |
| **多面板与导航** | `Tab` / `Shift+Tab` | 按顺序正/反向切换面板焦点 |
| | `Ctrl+1–4` | 直接聚焦面板 `#1–#4` |
| | `Ctrl+Shift+M` | 最大化当前面板 / 还原分屏树 |
| | `Enter` / `Backspace` | 打开进入 / 返回上级目录（最高可达「此电脑」） |
| | `Alt + ← / →` | 后退 / 前进历史目录 |
| | `Ctrl+U` / `Ctrl+=` | 交换当前与目标面板 / 同步目标面板到当前目录 |
| | `Ctrl+L` | 地址栏直接输入路径跳转 |
| **标签与选择** | `Space` | 勾选当前项并下移（文件夹自动计算大小） |
| | `Shift + 单击/方向键` | 连续范围多选（`Ctrl/⌘+单击` 离散多选，`Ctrl/⌘+A` 全选） |
| | `Ctrl+T` / `W` / `Tab` | 新建 / 关闭 / 切换标签（`Ctrl+Shift+T` 恢复误关标签） |
| **搜索与工具** | `Ctrl+F` | 跨目录秒搜定位悬浮窗（`Tab` 切范围、`→` 动作栏） |
| | `直接打字` 或 `/` | 当前目录快速筛选（支持中文拼音 / 首字母） |
| | `Ctrl+Shift+F` | 高级 / 文件内容搜索 |
| | `Ctrl+D` / `H` / `R` | 收藏夹 / 隐藏文件开关 / 刷新 |
| | `Alt+Shift+Enter` | 异步计算当前目录全部子文件夹大小 |
| | `Ctrl+,` / `F1` | 偏好设置 / 关于与快捷键速查 |

---

## 命令行参数与 Listary 联动 / CLI & Listary

### 常用命令行参数

| 参数 | 说明 |
| :--- | :--- |
| `<path>` | 启动或唤醒已运行实例并打开目录；若传入文件路径，自动定位并选中该文件 |
| `--select <path>` / `/S <path>` / `/select,<path>` | 强制打开父目录、选中目标文件并居中滚动高亮 |
| `--new-tab` / `/T` | 在新标签页中打开目标路径，不覆盖当前标签 |
| `/O` | 兼容 Total Commander 参数（单实例已为默认行为） |
| `--config-dir <dir>` | 指定自定义配置与日志目录 |
| `--new-window` | 跳过单实例转发，强制新开独立窗口 |

### Listary 配置步骤（Windows）

1. 打开 **Listary 选项 → 常规（General）→ 打开文件夹方式（Open Folder With）**，选择 **自定义（Custom）**。
2. **路径（Path）** 选择你的 `rust-commander.exe`。
3. **参数（Parameter）** 填入：
   - 打开文件夹并兼容文件定位：`"%1"`（新标签打开可写 `--new-tab "%1"`）
   - 独立定位并选中文件：`--select "%1"`（同样兼容 `/O /T /S "%1"` 与 `/select,"%1"`）

> **关于 Total Commander 内嵌右下角搜索条与 `Ctrl+G`**：这两项属于 Listary 闭源内部通过窗口类名白名单硬编码支持的集成，不向第三方新软件开放注册 API。日常在 RustCommander 内可**直接打字**即时拼音筛选当前目录，或全局双击 `Ctrl` 用 Listary 搜完回车直达 RustCommander，也可按 `Ctrl+Shift+F` 直接调用内置 Everything 索引搜索。

---

## 工程结构与源码构建 / Workspace & Build

- `crates/rc-vfs` — 虚拟文件系统抽象、`LocalFs`、`VirtualListFs`（零 GPUI 依赖）
- `crates/rc-core` — 双面板模型、双模式锁定标签、自然/拼音排序筛选、流式传输引擎、搜索、便携 TOML 配置、i18n、快捷键定义（零 GPUI 依赖）
- `crates/rc-platform` — 驱动器枚举与空间查询、三端文件剪贴板、回收站、单实例 IPC、本地时间格式化、Windows Everything IPC & `ShellExecuteW` / 属性对话框（零 GPUI 依赖）
- `crates/rc-ui` — GPUI `0.3.0` + `gpui-component` `1.2` 界面层、虚拟列表滚动、拖拽视觉反馈、三套右键菜单、设置与关于弹窗
- `crates/rc-app` — 瘦二进制入口、CLI 解析、便携日志、三端图标与打包元数据

### 设计文档

- [Architecture / 架构设计](docs/architecture.md)
- [Multi-Pane Design / 多面板分屏设计](docs/multi-pane-design.md)
- [MVP Specification / MVP 规格](docs/mvp-spec.md)
- [Roadmap / 路线图](docs/roadmap.md)

### 本地编译与测试

```bash
cargo test -p rc-vfs -p rc-core -p rc-platform
cargo clippy -p rc-vfs -p rc-core -p rc-platform --all-targets -- -D warnings
cargo build --release -p rc-app
```

> Linux 下编译 GUI 版本需提前安装 `libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libwayland-dev`、`libxcb1-dev`、`libxcb-render0-dev`、`libxcb-shape0-dev`、`libxcb-xfixes0-dev`、`libfontconfig1-dev`、`libfreetype6-dev`、`libasound2-dev`、`pkg-config`。三端正式发布包由 [GitHub Actions](.github/workflows/ci.yml) 自动构建。

## 开源协议 / License

本项目由 **[SureWing](https://github.com/SureWing)** 维护，采用 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双协议开源。

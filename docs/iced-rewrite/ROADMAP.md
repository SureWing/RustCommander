# RustCommander · iced 重写路线图

> **状态：规划文档（2026-12-31）。** 配套 [ARCHITECTURE.md](./ARCHITECTURE.md)（架构、已核实的 iced 0.14 行为、风险清单）。
> 本文只排顺序与验收标准，不写实现。文中带 `[M?]` 的文件名是计划位置，尚不存在。
> 工期是**单人全职的粗估**（按旧版 UI 约 1.58 万行的规模），只用来排优先级，不是承诺。

## 0. 里程碑总览

| 里程碑 | 目标 | 粗估 | 一句话验收 |
| :--- | :--- | :--- | :--- |
| **M0** | 让工作区重新可编译，把未提交的 v0.2.10 落到分支 | 0.5–1 天 | `cargo check --workspace` 与后端单测全绿，CI 绿 |
| **M1** | 骨架与可行性：窗口、渲染、字体、虚拟列表、目录加载 | 3–5 天 | 无 GPU 的 PVE 虚拟机上能启动、显示中文、打开 10 万行目录并流畅滚动；Windows 启动即最大化 |
| **M2** | 面板交互与标签：选择、标签、地址栏、排序过滤、监听、图标、持久化 | 1.5–2 周 | 不做文件操作时，日常浏览体验与旧版一致 |
| **M3** | 文件操作、剪贴板、拖放与框选 | 2–3 周 | 双面板互拷 / 互拖 / 删除 / 重命名可用，冲突与取消正确 |
| **M4** | 弹窗与工具：搜索、QuickJump、算大小、压缩解压、属性、设置、热表、菜单 | 3–4 周 | 旧版 `ActiveModal` 除 `None` 外的 18 个弹层全部有对应实现 |
| **M5** | 平台集成：单实例 IPC、完整 CLI、SendTo、默认文件管理器、原生桥 | 2 周 | 三端各自的功能与旧版对齐 |
| **M6** | 对齐、性能与打磨：i18n、主题、低配模式、回归 | 2 周 | 手测清单全过；性能数据达标 |
| **M7** | 切换默认与清理：文档、产物、是否移除旧 UI | 1 周 | 发布一个可替代旧版的 iced 版本 |

合计约 **11–14 周**（不含后端 `rc-core` / `rc-platform` 的新增功能）。

**依赖关系**：M0 → M1 → M2 → M3 → M4 → M5 → M6 → M7 基本串行。M4 与 M5 可部分并行（不同文件）；M6 的性能项可以从 M1 起持续做。

## 1. M0 · 前置：让工作区回到可编译

现在 `main` 上的未提交改动**编译不过**，iced 脚手架从未编译过。先把地基弄平，再谈架构。

| # | 任务 | 说明 |
| :--- | :--- | :--- |
| 0.1 | 修 3 处编译错误 | `rc-platform/src/single_instance.rs:75`（`E0106`，`make_name` 补 `<'a>`）；`rc-core/src/tabs.rs:358`、`:379`（`E0499`，`drain(..)` 循环里调用 `self.push_closed_history`，先收集再统一写入） |
| 0.2 | 后端回归 | `cargo check --workspace`、`cargo test -p rc-core -p rc-platform -p rc-vfs` |
| 0.3 | 提交 v0.2.10 | 把 36 个文件的审计修复提交到**分支**（如 `fix/v0.2.10-audit`），不要直接推 `main`；commit message 写清范围与修掉的问题 |
| 0.4 | 脚手架首次编译 | `cargo check -p rc-ui-iced -p rc-app-iced`；预期有一批 API 偏差，逐个对照 ARCHITECTURE §2.1 修 |
| 0.5 | 改名 | `state::Action` → `UiAction`，加 `From<rc_core::keymap::Action>`（避免与 `rc_core::keymap::Action` 重名） |
| 0.6 | iced feature | workspace 的 `iced` 依赖加 `sysinfo`（启动日志记录实际渲染后端） |
| 0.7 | CI | 加 `rc-ui-iced` / `rc-app-iced` 的 check + test；加两条架构守卫（`state/` 不含 `iced`；`cargo tree -p rc-core` 不含 `iced` / `gpui`） |

**验收**：`cargo check --workspace` 通过；后端单测通过；CI 在三端都绿；`cargo run -p rc-app-iced -- --software` 在 Linux 桌面能出窗口。

## 2. M1 · 骨架与可行性

**目标**：尽早证伪风险 1、4、5、6、7。如果 tiny-skia + 无 GPU + 中文字体 + 启动最大化这条底线不成立，要在这里改方案，而不是等到 M6。

**交付物（按层）**

| 层 | 内容 |
| :--- | :--- |
| `rc-app-iced` | 启动参数（`--software` / `RC_SOFTWARE_RENDER` → `ICED_BACKEND=tiny-skia`）、日志、配置与标签加载、窗口几何 |
| `app.rs` | `iced::application` 装配、`window::Settings { maximized, size, min_size }`、`Effect → Task`、`UiEffect → operation::scroll_to` |
| `state/` | `AppState`、`UiAction`、`BackendEvent`、`Effect`、`reducer::{boot, reduce, apply}`、`PaneGenerations`（已有雏形，补齐 + 单测） |
| `services/fs.rs` | 目录读取（本地 / 驱动器 / 虚拟列表占位）、用系统程序打开 |
| `view/` | 工具栏占位、双面板布局（左右 / 上下 / 单面板）、列表表头、状态栏 |
| `widgets/virtual_list.rs` | 方案 A：spacer + 可见行 + `on_scroll` 视口；纯函数单测 |
| `keymap.rs` | ↑ ↓ Home End Enter Tab Backspace、Ctrl+R、Ctrl+H（其余键位留到 M3 / M4） |
| `theme.rs` | 颜色 / 行样式 token |
| 字体 | 确认 `default_font` 与 CJK fallback；必要时内置子集字体并用 `.font(bytes)` 注册 |

**验收标准**

- 在**没有 GPU 的 PVE 虚拟机**上，`--software` 与默认模式都能启动并显示中文界面；日志里能看到实际后端（`iced::system::information()`）。
- 10 万行目录能打开、滚动；每帧只构建可见行（加计数器或日志验证）；把实测帧率 / 启动耗时写进本文档。
- Windows（本地与 RDP）启动即为最大化，没有"先小窗再放大"。
- Windows 中文输入法下，列表获得焦点时输入不误触快捷键。
- 三端 `cargo check` 通过。

**手测清单**：三端各启动一次；PVE（SPICE / noVNC / RDP）各启动一次；打开空目录、不存在的路径、无权限目录（必须清空旧列表）；快速切换目录 20 次（验证代数丢弃）；最大化 / 还原 / 改尺寸。

**spike**：风险 1（tiny-skia 帧率）、4（IME）、5（CJK 字体）、6（启动最大化）、7（wgpu 探测）。

## 3. M2 · 面板交互与标签

**目标**：不做文件操作时，浏览体验与旧版一致。

**交付物**

| 子系统 | 内容 |
| :--- | :--- |
| 选择 | 单选、Ctrl 追加、Shift 区间、空格 / Insert 切换并下移、全选、取消选择；`state/selection.rs` 纯函数 + 单测 |
| 行命中 | `HitTestMode::NameOnly`：只有图标 + 文件名算点中；行尾空白列 / 底部空白算面板空白，双击返回上一级 |
| 标签 | 新建、关闭、锁定（`TabLockMode`）、别名与颜色、关闭其他 / 关闭右侧、恢复已关闭、跨面板移动（`PaneTabManager`） |
| 导航 | 上一级、后退 / 前进、驱动器列表、地址栏（面包屑 + 编辑）、刷新 |
| 排序 / 过滤 | 表头点击排序（`sort_entries`）、快速过滤（`QuickFilter`）、隐藏文件切换 |
| 目录监听 | `services/watcher.rs`（notify，150 ms 去抖）→ `BackendEvent::FsChanged` → 仅刷新受影响面板 |
| 图标 | 占位图标 + 原生图标异步补齐；`widgets/icon.rs` 缓存（`Handle` 不每帧新建） |
| 布局 | 左右 / 上下 / 单面板切换 |
| 状态栏 | 条目数、选中数与大小 |
| 持久化 | `services/persist.rs`：配置、标签、窗口几何（去抖写入；`persist_enabled == false` 时跳过） |

**验收标准**

- 旧版所有浏览类快捷键在 iced 版行为一致（以旧版为准逐项对照）。
- 标签锁定后，目录切换不影响锁定标签；关闭其他 / 关闭右侧后"恢复已关闭"可用。
- 在目录里新建 / 删除文件（用外部程序），面板自动刷新且光标与选择尽量保持。
- 关闭再启动，窗口几何、标签、配置恢复。
- 选择 / 排序 / 过滤 / 代数逻辑有单测覆盖。

**手测清单**：跨面板切换；锁定标签下各种操作；面包屑溢出折叠；快速过滤与排序组合；只读目录；符号链接；超长路径（Windows `\\?\`）；网络盘断开。

**spike**：风险 8（超大 spacer 的滚动条 / 滚轮手感；不行就切到自定义 `Widget` 方案 B）。

## 4. M3 · 文件操作、剪贴板与拖放

**目标**：双面板的核心价值——互拷、互拖。

**交付物**

| 子系统 | 内容 |
| :--- | :--- |
| 传输 | F5 / F6 复制 / 移动到对面板；`rc_core::transfer` 引擎；队列、进度（≤ 10 Hz）、取消、冲突弹窗（覆盖 / 跳过 / 自动改名 / 仅较新 / 取消 / 全部应用） |
| 删除 | F8 删除（回收站 / 永久）、确认弹窗、完成后刷新 |
| 重命名 / 新建 | F2 重命名、F7 新建文件夹 / 文件（`generate_copy_name`、`rename_stem_range`） |
| 剪贴板 | Ctrl+C / X / V（`rc_platform::clipboard`），内部 cut 标记与"剪切后源被删"的一致性 |
| 手势 | `state/gesture.rs` 状态机 + `widgets/gesture_layer.rs` 全窗口捕获层 + `widgets/marquee.rs`（canvas 框选）+ `widgets/drag_ghost.rs` |
| 内部拖放 | 面板 → 面板空白 / 文件夹行 / 标签 / 地址栏；模式判定用 `rc_core::resolve_drop_intent`；悬停高亮；边缘自动滚动 |
| 右键拖拽 | 右键拖拽菜单（复制 / 移动 / 取消） |
| 外部拖放 | 拖入：`window::events()` 的 `FileHovered` / `FileDropped`；拖出：Windows OLE（`platform.rs` + `rc-platform`） |
| Toast | 右下角提示，带 token 自动过期 |

**验收标准**

- 复制 / 移动 / 删除 / 重命名 / 新建与旧版结果一致；失败有明确提示，队列不会卡死（终态事件铁律）。
- 传输可取消，取消后不残留 `.rc_part`；同名冲突的 5 种选择都正确；`apply_to_all` 生效。
- 内部拖放：跨面板默认复制、Shift 移动；同面板拖入子文件夹默认移动、Ctrl 复制；拖到标签复制且不切换（锁定标签也可用）。
- 框选：Ctrl / Shift 组合正确；拖出窗口再松开，状态能自愈（不会卡在拖拽中）。
- 手势状态机有单测覆盖（阈值、模式判定、自愈）。

**手测清单**：大文件传输中取消；同名目录合并；只读目标；磁盘满；跨卷移动；拖到自身 / 子目录；拖出到记事本 / Explorer；从 Explorer 拖入；传输中关闭窗口。

**spike**：风险 2（窗口外释放）、3（OLE 与事件循环）。

## 5. M4 · 弹窗与工具

**目标**：把旧版 `ActiveModal` 除 `None` 外的 18 个弹层全部落地，并接上可配置键位。

| 弹层 / 工具 | 内容 |
| :--- | :--- |
| 搜索 | 内置引擎 + Everything（`rc_core::search`、`rc_platform::everything`）；结果流式进入面板；可停止；代数 + `Task::abortable` |
| QuickJump | 模糊跳转（`rank_and_dedup_quick_jump_hits`）、结果列表、键盘选择 |
| 文件夹大小 | `calculate_folder_size` / 可取消版本；进度与取消 |
| 压缩 / 解压 | `compress_to_zip_with_progress` / `extract_archive_with_progress`；进度条 |
| 属性 | 文件 / 文件夹属性（Windows 走原生属性页） |
| 重命名 / 新建 / 地址栏 / 标签别名 | M3 已有雏形，这里补全校验与错误提示 |
| 热表 Hotlist | `HotlistConfig` 列表、跳转、增删 |
| 设置 | 全部 `AppConfig` 项，含渲染后端（自动 / 软件）与低配视觉开关 |
| 关于 | 版本、渲染后端、协议 |
| 键位配置 | 从 `rc_core::KeymapConfig` 读取；`keymap.rs` 只做事件 → 绑定名映射 |
| 右键菜单 | 自绘菜单（条目 / 空白 / 标签 / 表头四类）+ Windows 原生 Shell 菜单；SendTo 子菜单 |
| 冲突 / 确认删除 / 确认关闭锁定标签 / 标签拖放菜单 | M3 已有雏形，这里补全 |

**验收标准**

- 旧版每个弹层在 iced 版都有对应实现，打开 / 取消 / 替换的行为一致；替换弹窗会取消旧 worker。
- 弹窗打开时，面板不响应点击、右键、hover、快捷键（铁律 4、6）。
- 弹窗内的 Esc / Enter / Tab / 方向键在 `text_input` 获得焦点时仍然有效。
- 搜索可停止，停止后不再有结果落地。

**手测清单**：每个弹层各开一次，逐项对照旧版；搜索大目录；Everything 未安装 / 版本不匹配；算大小中取消；压缩中取消；菜单贴近屏幕右 / 下边缘时翻转。

**spike**：风险 9（菜单定位与键盘导航）。

## 6. M5 · 平台集成

| 子系统 | 内容 |
| :--- | :--- |
| 单实例 | `SingleInstanceGuard` 的接收端 → `subscriptions.rs`（`stream::channel`）→ `BackendEvent::IncomingInstance`；`--new-window` 保持"独立进程、不持久化" |
| 完整 CLI | 把旧版 `rc-app/src/main.rs` 的参数解析完整移植（`--config-dir` / `--new-window` / `--select` / `--new-tab` / `--software` / 位置参数） |
| SendTo | `rc_platform::sendto` 枚举与调用 |
| 默认文件管理器 | `rc_platform::default_fm` 的启用 / 恢复 |
| 原生桥 | `platform.rs`：`show_native_context_menu`、`start_external_drag`、`show_properties`、`bring_to_front`；全部在主线程 |
| 系统集成 | 窗口图标、任务栏 / Dock 行为、Wayland 与 X11 下的表现、macOS 菜单栏与全屏 |

**验收标准**

- 第二个实例把路径转发给已有实例并在其中打开；`--new-window` 行为与旧版一致。
- 三端各自的平台功能与旧版对齐（Windows：Shell 菜单 / OLE / SendTo / 属性页；macOS / Linux：按旧版现状）。
- 原生调用不阻塞事件循环（拖出、菜单、属性页打开时界面仍可重绘）。

**手测清单**：双开；带路径启动；`--select` / `--new-tab`；便携目录；Linux Wayland 会话；macOS 全屏与空格切换。

## 7. M6 · 对齐、性能与打磨

| 项 | 内容 |
| :--- | :--- |
| i18n | 接入 `rc_core::i18n`（`t(TextKey)`），替换硬编码中文 |
| 主题 | 浅色 / 深色 / 跟随系统（`ThemeMode`），高 DPI 下的行高与图标尺寸 |
| 低配模式 | 关阴影 / 半透明 / 动画；图标缓存上限可配 |
| 性能 | 10 万行目录滚动、启动耗时、内存占用；在 PVE（2 vCPU / 4 GB）上记录数据 |
| 回归 | 逐项对照旧版手测清单；把差异列成表并决定"修 / 接受 / 延后" |
| 测试 | 补齐 reducer 与 service 的单测；CI 稳定 |

**验收标准**

- 手测清单全部通过，差异表清零或逐项有结论。
- PVE 上 tiny-skia 模式的滚动与启动数据达到 M1 记录的基线，没有回退。
- 三端 CI 绿。

## 8. M7 · 切换默认与清理

| 项 | 内容 |
| :--- | :--- |
| 文档 | README、`docs/architecture.md` 更新为 iced 版；本目录两份文档归档为"历史"或删除 |
| 产物 | 三端打包、安装包、CI 发布流程 |
| 清理 | 是否删除 `rc-ui` / `rc-app`（旧 GPUI 版）——**由你决定**；删除前确认没有功能只存在于旧版 |
| 版本 | 版本号与发布说明 |

**验收标准**：发布一个可替代旧版的 iced 版本；三端安装包可用。

## 9. 功能对齐矩阵（旧版功能 → 里程碑）

| 旧版功能 | 来源 | 里程碑 |
| :--- | :--- | :--- |
| 目录加载 / 刷新 / 上一级 / 前进后退 | `reload_pane` `navigate_*` `go_back` `go_forward` | M1 / M2 |
| 隐藏文件切换 | `ToggleHidden` | M1 |
| 虚拟列表、列（名称 / 大小 / 时间） | `uniform_list` | M1 |
| 选择、全选、光标 | `MoveCursor` 等 | M2 |
| 标签（新建 / 关闭 / 锁定 / 别名 / 颜色 / 跨面板） | `PaneTabManager` | M2 |
| 驱动器列表 | `DrivesLoaded` | M2 |
| 排序、快速过滤 | `sort_entries` `QuickFilter` | M2 |
| 目录监听 | `FsChanged` | M2 |
| 原生图标 | `NativeIconReady` | M2 |
| 地址栏 | `AddressBar` | M2 |
| 窗口几何、配置、标签持久化 | `persist_state` | M2 |
| 传输（复制 / 移动 / 冲突 / 进度 / 取消） | `Transfer` `start_transfer` | M3 |
| 删除与确认 | `ConfirmDelete` `execute_delete` | M3 |
| 重命名、新建 | `Rename` `NewItem` | M3 |
| 剪贴板（复制 / 剪切 / 粘贴） | `copy_or_cut_clipboard` `paste_clipboard` | M3 |
| 内部拖放、框选、右键拖拽 | `handle_drop` `update_marquee_selection` `RightDragMenu` | M3 |
| 外部拖入 / 拖出 | `handle_external_drop` | M3 |
| Toast | `show_toast` | M3 |
| 搜索（内置 / Everything） | `Search` `SearchEngineInfo` | M4 |
| QuickJump | `QuickJump` `QuickJumpResults` | M4 |
| 文件夹大小 | `FolderSize` `FolderSizeProgress` | M4 |
| 压缩 / 解压 | `ArchiveProgress` `ArchiveFinished` | M4 |
| 属性 | `Properties` | M4 |
| 热表 | `Hotlist` | M4 |
| 设置、键位配置 | `Settings` `KeymapConfig` | M4 |
| 自绘右键菜单（四类） | `ContextMenu` `ContextMenuKind` | M4 |
| 关于 | `About` | M4 |
| 原生 Shell 菜单 | `open_native_menu_*` | M4 / M5 |
| SendTo | `SendToMenu` `invoke_sendto_item` | M5 |
| 单实例 IPC、完整 CLI | `IncomingInstancePaths` | M5 |
| 默认文件管理器 | `open_default_fm_*` | M5 |
| i18n、主题 | `rc_core::i18n` `ThemeMode` | M6 |
| 缩略图 / 网格视图、预览面板、标签颜色标记、多重命名、目录对比、撤销栈、远程 VFS、自定义工具栏 | `docs/roadmap.md` Phase 2 / 3 | 迁移完成后再排（不在本路线图内） |

## 10. 每个里程碑的通用完成定义（DoD）

1. `cargo check --workspace` 在三端通过；`cargo test -p rc-ui-iced` 通过。
2. 架构守卫通过（`state/` 不含 `iced`；`rc-core` 不含 UI 框架）。
3. 新增的 reducer 逻辑有单测；异步源带代数 / job id。
4. 手测清单逐项勾选，结果记录在 PR 描述里。
5. ARCHITECTURE.md 中对应的"待实测"项更新为结论（实测数据或改方案）。
6. 每个里程碑一个分支（如 `iced/m1-skeleton`），合并到 `main`；是否提交 / 推送由你决定。

## 11. 建议的分支与提交顺序

```
main
 ├─ fix/v0.2.10-audit        ← M0：现有 36 个文件的未提交修复
 └─ iced/m1-skeleton         ← M1
     └─ iced/m2-panes-tabs   ← M2（以此类推）
```

在 M0 完成前，不要在 `main` 上直接堆 iced 的改动：当前工作区编译不过，混在一起会让"哪一次改动弄坏了什么"无法追溯。

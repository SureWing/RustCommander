# RustCommander · iced 重写架构方案

> **状态：规划文档（2026-12-31）。** 代码侧目前只有**从未编译通过**的脚手架（`crates/rc-ui-iced`、`crates/rc-app-iced`）。本文描述目标架构；所有关于 iced 0.14 的结论都对照 `~/.cargo/registry` 里的源码核实过，并标了出处，未核实的标了"待实测"。
> 实施顺序见 [ROADMAP.md](./ROADMAP.md)。旧 GPUI 版（`rc-ui` / `rc-app`）在迁移完成前保持可编译，作为功能参照与回归基线。

## 1. 目标与硬约束

| 约束 | 架构上的应对 |
| :--- | :--- |
| 跨三端（Windows / macOS / Linux） | 只用 iced（winit 0.30）+ 现有 `rc-platform` 分平台实现；不引入平台专属 UI 框架 |
| 无 GPU 虚拟机（PVE + RDP / SPICE / noVNC） | iced 默认同时编入 `wgpu` + `tiny-skia`；wgpu 起不来自动回退纯 CPU；`--software` / `RC_SOFTWARE_RENDER=1` 强制 tiny-skia（§7） |
| 万级文件目录流畅 | 定高虚拟列表，只构建可见行（§6.1） |
| 业务逻辑可测、以后还能再换 UI | `state/` 层禁止 import `iced`，规则全部用纯单测覆盖（§9、§10） |
| 后端零重写 | `rc-vfs` / `rc-core` / `rc-platform` 不改公开接口，直接复用 |
| 协议 | iced 为 MIT，与仓库 `MIT OR Apache-2.0` 一致 |
| 行为与旧版一致 | 指针语义、拖放模式、冲突处理等沿用 `docs/architecture.md` 的定义；旧版行为是验收基线 |
| 单进程单窗口 | 沿用旧版 `--new-window` 语义（跳过单实例守卫、`persist_enabled = false`），iced 侧不维护多窗口状态表 |

## 2. 技术选型

- **iced 0.14.0**（`iced_core` / `iced_widget` 0.14.2 / `iced_winit` 0.14.1 / `iced_runtime` / `iced_futures`；winit 0.30.13）。
- workspace 依赖：`iced = { version = "0.14", features = ["tokio", "image", "advanced", "canvas"] }`，建议追加 **`sysinfo`**（`iced::system::information()` 记录实际渲染后端，见 §7）。
- 保留 iced 默认 feature（同时含 `wgpu` 与 `tiny-skia`）。
- 没选 Tauri：WebView2 / WebKitGTK 在无 GPU VM 上重且行为不一致，前端还得另起一套技术栈。
- 没把 Slint 放首位：许可证与 DSL 学习成本；iced 的 Elm 架构与现有 GPUI 代码（状态结构体 + `UiMessage` + channel）几乎同构，迁移成本最低。

### 2.1 已核实的 iced 0.14 行为 → 架构含义

| # | 事实（出处） | 架构含义 |
| :--- | :--- | :--- |
| 1 | 后端候选来自 `ICED_BACKEND` 环境变量（逗号分隔）或默认 `[None]`；每个候选先试 wgpu 再试 tiny-skia（`iced_renderer-0.14.0/src/fallback.rs:278`）。wgpu 合成器只接受 `None` / `"wgpu"`，tiny-skia 合成器只接受 `None` / `"tiny-skia"` / `"tiny_skia"`（各自 `window/compositor.rs`）。`iced::Settings` **没有** backend 字段。 | 后端只能在进程启动、进入事件循环前用环境变量选。`main.rs` 里 `set_var("ICED_BACKEND", …)` 的位置是对的（§7）。 |
| 2 | iced_winit 用 `with_visible(false)` 建窗，首个 UI 构建完成后才 `raw.set_visible(true)`（`iced_winit-0.14.1/src/lib.rs:327,697`）；winit 在 Windows 上 `CreateWindowExW` 之后立即 `set_maximized(true)`（`winit-0.30.13/src/platform_impl/windows/window.rs:1362,1402`）。`iced_runtime::window` 没有 `show` 任务。 | `window::Settings { maximized: true }` 在窗口可见前生效，理论上没有旧 GPUI 版的"小窗再放大"闪烁；**M1 必须在 Windows / RDP 上实测**（§8）。 |
| 3 | `keyboard::listen()` 只产出 `Status::Ignored` 的按键（`iced_futures/src/keyboard.rs`）；`event::listen_with(f)` 拿到**两种**状态的事件（过滤掉 `RedrawRequested` / `SystemThemeChanged`）。 | 全局快捷键走 `keyboard::listen()`（输入框优先）；弹窗 / 菜单里的 Esc、Enter、Tab、方向键走 `event::listen_with`（§6.5）。 |
| 4 | `stack` 的 base 子节点**自顶向下**（逆序）更新，遇到第一个 `Captured` 即停；上层子节点 `mouse_interaction != None` 时，下层收到 `Cursor::Levitating`（`position()` 为 `None`）（`iced_widget-0.14.2/src/stack.rs:231-277`、`iced_core/src/mouse/cursor.rs`）。 | 弹层 / 手势层用"stack 普通子节点 + 捕获型 `mouse_area`"实现；上层只要声明非 `None` 的 `interaction`，下层就整体失去 hover / 点击（§6.2、§6.4）。 |
| 5 | 根 overlay 先于 base 收到事件；overlay `Captured` → base 收不到；overlay 的 `mouse_interaction != None` → base 收到 `Cursor::Unavailable`（`iced_runtime-0.14.0/src/user_interface.rs:184-400`）。但 `stack` 多个子节点各自的 overlay 会被 `Group` **全部**派发、不短路（`iced_core-0.14.0/src/overlay/group.rs:74-88`）。 | **不要靠"多个 overlay 叠放"做事件分层**。所有弹层都写成 stack 的普通子节点。 |
| 6 | `mouse_area`：`on_press` / `on_double_click` / `on_right_press` / `on_middle_press` 会捕获事件；`on_release` / `on_right_release` / `on_middle_release` **不**捕获；`on_move` / `on_enter` / `on_exit` 只在光标位于其 bounds 内时触发（`iced_widget-0.14.2/src/mouse_area.rs`）。 | "挡住下层"必须给 backdrop 显式挂 press 处理器 + 非 `None` 的 `interaction`，不能指望"没有处理器就不会穿透"（§6.4）。手势层的 release 靠状态机，不靠捕获。 |
| 7 | `text_input` 只有 `on_input` / `on_submit` / `on_paste` 等，**整个 iced_widget 0.14.2 没有 `on_key_press`**。 | 弹窗按键只能来自 `event::listen_with` 的双状态通道（#3）。 |
| 8 | iced_widget 0.14.2 **没有 `dnd` 模块**；`table` 会构建全部行，不虚拟化。 | 拖放与虚拟列表都要自己做（§6.1、§6.3）。 |
| 9 | `window::run(id, f)` 的 `f` 拿到 `&dyn Window`（`HasWindowHandle`）；`window::events()` 产出 `(Id, window::Event)`，含 `Opened` / `Moved` / `Resized` / `CloseRequested` / `Focused` / `Unfocused` / `FileHovered` / `FileDropped` / `FilesHoveredLeft`。 | 原生句柄桥（§6.10）、外部文件拖入（§6.3）、几何持久化（§6.9）都走这两个 API。 |
| 10 | `window::*` 任务清单里有 `open/close/resize/move_to/maximize/set_mode/screenshot/run/…`，**没有**显示窗口和抓鼠标（cursor grab）的 API。 | 拖出窗口释放时可能丢 release 事件，手势状态机必须能自愈（§6.2）。 |
| 11 | `Task::abortable` → `(Task, Handle)`；`Subscription::{run, run_with, batch, map, filter_map}`；`iced::stream::channel(size, async fn)` 把 `tokio::sync::mpsc` 变成 `Stream`。 | 长任务取消用 abortable；长期事件源（监听、传输、IPC）用 `stream::channel`（§6.6、§6.8）。 |
| 12 | `canvas::Program`（0.14）：`type State: Default`，`fn update(..) -> Option<canvas::Action<Message>>`，`fn draw(..) -> Vec<Geometry>`，`fn mouse_interaction(..)`。 | 框选矩形、拖拽幽灵等自绘元素用 canvas（§6.2）。 |
| 13 | `image::Handle::from_rgba(w, h, pixels)` / `from_bytes`（`iced_core-0.14.0/src/image.rs:136,147`）。 | 原生图标 → `Handle` 缓存，**不要每帧新建 Handle**（§6.7）。 |
| 14 | `scrollable::on_scroll(Viewport)`（`absolute_offset()`、`bounds()`）；`operation::scroll_to(id, AbsoluteOffset)`（`iced_core-0.14.0/src/widget/operation/scrollable.rs:24,57,90`）。 | 虚拟列表的滚动位置来自 `on_scroll`；键盘移动光标后用 `scroll_to` 保证可见（§6.1）。 |
| 15 | 文本渲染用 cosmic-text 的 `FontSystem::new_with_fonts`（`iced_graphics-0.14.0/src/text.rs:121`），会加载系统字体并做 fallback；内置字体只有 Iced-Icons 与 Fira Sans。 | 精简 PVE 虚拟机若没装 CJK 字体，中文会显示成豆腐块。**M1 必须验证，并决定是否内置一份 CJK 子集字体**（§11 风险 5）。 |

## 3. Crate 依赖图

```mermaid
flowchart TD
    app_iced["rc-app-iced (bin: rust-commander-iced)"] --> ui_iced["rc-ui-iced"]
    ui_iced --> core["rc-core"]
    ui_iced --> vfs["rc-vfs"]
    ui_iced --> platform["rc-platform"]
    ui_iced --> iced["iced 0.14 (wgpu + tiny-skia)"]
    core --> vfs
    app_gpui["rc-app (旧 GPUI, 冻结)"] --> ui_gpui["rc-ui (旧 GPUI, 冻结)"]
    ui_gpui --> core
```

`rc-core` 不依赖 iced / gpui（零 UI 框架不变量），CI 用 `cargo tree -p rc-core` 守卫。

## 4. 分层与数据流

```mermaid
flowchart TD
    view["view/ + widgets/ + theme.rs<br/>纯渲染: &App -> Element"] -- "Message" --> app["app.rs<br/>iced 胶水: update / subscription"]
    keymap["keymap.rs<br/>按键 -> UiAction"] --> app
    subs["subscriptions.rs<br/>键盘/窗口/监听/IPC/传输流"] --> app
    app -- "UiAction / BackendEvent" --> state["state/<br/>UI 无关 presenter (禁止 import iced)"]
    state -- "Vec of Effect" --> app
    app -- "Effect -> Task" --> services["services/<br/>异步执行器"]
    app -- "UiEffect" --> scroll["滚动等纯视觉操作"]
    services -- "BackendEvent" --> app
    services --> backend["rc-vfs / rc-core / rc-platform"]
    platform_rs["platform.rs<br/>原生窗口桥"] --> backend
```

### 4.1 五类消息及其契约

| 类型 | 方向 | 定义 | 语义 | 约束 |
| :--- | :--- | :--- | :--- | :--- |
| `UiAction` | view / keymap / 菜单 → reducer | `state/action.rs` | 用户意图 | 纯数据，不含句柄 / 闭包 / channel |
| `BackendEvent` | services / subscriptions → reducer | `state/event.rs` | 异步结果 | 必须带 generation 或 job id（§5.2） |
| `Effect` | reducer → app.rs → services | `state/effect.rs` | 副作用请求 | 只描述"做什么"，不含"怎么做" |
| `UiEffect` | reducer → app.rs | `state/effect.rs` | 纯视觉操作（滚动、聚焦） | 只在 `app.rs` 执行 |
| `ViewEvent` | view → app.rs | `message.rs` | 视口、原始按键、窗口尺寸等视图事件 | 不进 reducer；按键经 `keymap` 转成 `UiAction` |

> **命名注意**：`rc_core::keymap` 已经导出了 `Action`（27 个可配置动作）。脚手架里的 `state::Action` 与它重名。建议在 M1 之前把 UI 侧改名为 **`UiAction`**，并提供 `From<rc_core::keymap::Action> for UiAction`（键位表里的动作是 `UiAction` 的子集）。纯机械改动，越早越省事。

### 4.2 一次交互的完整数据流

```mermaid
sequenceDiagram
    participant V as view (file_list)
    participant A as app.rs
    participant R as state::reducer
    participant S as services
    participant B as rc-vfs
    V->>A: Message::Action(OpenEntry{pane,index})
    A->>R: reduce(state, action)
    R-->>A: [LoadDir{pane, generation, path}, Ui(ScrollToTop)]
    A->>S: services::run(LoadDir)
    S->>B: LocalFs::read_dir (tokio)
    B-->>S: Vec<FileEntry>
    S-->>A: Message::Backend(DirLoaded{generation,...})
    A->>R: apply(state, event)
    Note over R: generation 过期 → 直接丢弃
    R-->>A: [Ui(EnsureCursorVisible)]
```

`reduce` / `apply` 的签名固定为 `(&mut AppState, X) -> Vec<Effect>`：**同步、无 I/O、无随机数、无时间**（需要时间时由调用方注入），因此可以写表驱动单测。

### 4.3 目标目录结构

```
crates/rc-ui-iced/src
├── lib.rs
├── app.rs                 # iced 装配、Effect→Task、取消句柄表、视图态
├── message.rs             # Message = Action | Backend | View
├── keymap.rs              # 按键 → UiAction（两路通道，§6.5）
├── subscriptions.rs       # 长期事件源（§6.8）
├── platform.rs            # 原生窗口桥（§6.10）
├── theme.rs               # 颜色 / 样式 token
├── state/                 # 禁止 import iced
│   ├── mod.rs             # AppState
│   ├── action.rs          # UiAction
│   ├── event.rs           # BackendEvent
│   ├── effect.rs          # Effect / UiEffect
│   ├── reducer.rs         # boot / reduce / apply：全部业务规则
│   ├── generation.rs      # 代数
│   ├── modal.rs           # ModalState（单槽）
│   ├── gesture.rs         # 指针状态机（纯数据）            [M3]
│   ├── selection.rs       # 选择 / 光标 / 框选区间辅助       [M2]
│   ├── transfer.rs        # 传输队列视图态                  [M3]
│   └── settings.rs        # 设置草稿                        [M4]
├── services/              # 唯一做 I/O 的地方
│   ├── mod.rs             # Effect → Task<Message>
│   ├── fs.rs              # 目录读取 / 打开
│   ├── persist.rs         # 配置 / 标签 / 几何               [M2]
│   ├── watcher.rs         # notify → FsChanged              [M2]
│   ├── icons.rs           # 原生图标 → image::Handle        [M2]
│   ├── transfer.rs        # 接 rc_core::transfer            [M3]
│   ├── search.rs          # 搜索 / QuickJump                 [M4]
│   ├── archive.rs         # 压缩 / 解压                      [M4]
│   ├── folder_size.rs                                       [M4]
│   └── ipc.rs             # 单实例消息                       [M5]
├── view/                  # 纯函数渲染，不改状态
│   ├── mod.rs             # root = stack![base, gesture?, modal?, toast]
│   ├── toolbar.rs  pane.rs  file_list.rs  tab_bar.rs  status_bar.rs
│   ├── address_bar.rs  header.rs                              [M2]
│   └── modals/            # 每弹窗一个文件                    [M4]
└── widgets/
    ├── virtual_list.rs    # 纯数学（已有）
    ├── icon.rs            # 图标缓存                          [M2]
    ├── gesture_layer.rs   # 全窗口手势捕获层                  [M3]
    ├── marquee.rs         # canvas 框选矩形                   [M3]
    ├── drag_ghost.rs      # 拖拽跟随元素                      [M3]
    └── context_menu.rs    # 自绘菜单                          [M4]
```

## 5. 状态模型

### 5.1 业务态与视图态的边界

| | `AppState`（业务态） | `App` 的其余字段（视图态） |
| :--- | :--- | :--- |
| 内容 | `config`、`paths`、`model: DualPaneModel`（面板 / 标签 / 选择 / 光标 / 排序 / 过滤）、代数、`modal`、`gesture`、`transfers`、`clipboard`、`toasts`、`drives`、`status` | 两个面板的滚动视口、hover 行、已解码的 `image::Handle` 缓存、worker 取消句柄、窗口尺寸 |
| 判据 | 影响业务结果 | 只影响渲染；丢失后能自动重建 |
| 可测性 | 纯单测 | 不测 |

### 5.2 代数与取消：每个异步源都要有"过期"判据

| 异步源 | 过期判据 | 取消方式 |
| :--- | :--- | :--- |
| 目录加载 | 面板代数（`PaneGenerations`）+ 路径相等 | 自然结束 |
| 目录监听 | 监听集合与当前面板路径一致 | 重建监听集合 |
| 搜索 | 全局搜索代数 | `Task::abortable` |
| QuickJump | 全局 QuickJump 代数 | `Task::abortable` |
| 文件夹大小 | 目标路径相等 | 协作式 token（`folder_size_cancellable_sync`） |
| 压缩 / 解压 | job id | job 完成或弹窗关闭 |
| 传输 | job id（每个 job 独立，不共用代数） | `TransferControl` 取消 + 清理 `.rc_part` |
| 原生图标 | 缓存 key（按 key 覆盖，无代数） | 不取消 |

### 5.3 弹窗状态

`ModalState` 是**单槽**枚举（对应旧版 `ActiveModal`）：`None` | `Conflict` | `Search` | `QuickJump` | `Settings` | `Rename` | `NewItem` | `AddressBar` | `TabAlias` | `Hotlist` | `ContextMenu` | `RightDragMenu` | `ConfirmDelete` | `About` | `Properties` | `FolderSize` | `TabDropMenu` | `ConfirmCloseLockedTab` | `SendToMenu`。

- 每个变体自带子状态（输入文本、列表光标、滚动位置…），子状态归该变体所有。
- 切换规则集中在 `reducer`：`open_modal(next)` 统一产出"取消旧 worker + 打开新弹窗"的 Effect，不允许视图层直接改 `modal`（铁律 5）。

## 6. 关键子系统设计

### 6.1 虚拟列表

- 方案 A（默认）：定高行；`scrollable` 内放 `[顶部 spacer][可见行][底部 spacer]`；`on_scroll` → `ViewEvent::ListScrolled` 记录视口；`widgets/virtual_list.rs` 的 `visible_range` / `scroll_to_reveal` 是纯函数，负责可见区间和"让光标可见"的偏移。
- 已知代价：spacer 总高 = N × 行高（10 万行 × 20px ≈ 200 万 px）。f32 精度足够，但滚动条比例、滚轮步长、Home / End 的手感可能与 Total Commander 有差异。
- 方案 B（备选）：自定义 `Widget`，自己处理滚轮、偏移与绘制。几何计算已经在 `virtual_list.rs` 的纯函数里，切换成本低。**触发条件**：M2 实测滚动不跟手、滚动条异常或帧率不达标。
- 行内命中（沿用旧版 `HitTestMode::NameOnly`）：只有图标 + 文件名区域算"点中条目"；点击行尾空白列、底部空白 = 点中面板空白（双击返回上一级）。实现上把命中区做成独立 `mouse_area`，其余列不捕获事件，事件落到列表级 `mouse_area`。
- 排序 / 过滤后的"可见条目"由 `rc-core`（`sort_entries` / `QuickFilter`）决定，虚拟列表只认索引，不自己排序。

### 6.2 指针状态机（点击 / 框选 / 拖拽 / 右键拖拽）

状态（纯数据，`state/gesture.rs`）：

```
Idle
Pressing      { pane, origin, hit: Row{index} | Blank, button }
Dragging      { source, origin, current, mode: Copy|Move, hover: DropTarget }
Marquee       { pane, origin, current, base_selection }
RightDragging { source, origin, current }
```

- 阈值沿用旧版：左键在条目上移动 > 5px → 拖拽；左键在空白上移动 > 5px → 框选；右键移动 > 6px → 右键拖拽菜单。
- **捕获机制**：进入 `Dragging` / `Marquee` / `RightDragging` 后，root 视图在 stack 顶层插入全窗口 `mouse_area`（`widgets/gesture_layer.rs`），挂 `on_move` / `on_release` / `on_right_release`，并设 `.interaction(Interaction::Grabbing)`。依据 §2.1 #4，下层面板收到 `Cursor::Levitating`，不再响应 hover / 点击；手势结束后移除该层。
- **不依赖 overlay**（§2.1 #5）。
- **丢失事件自愈**：没有 cursor grab（§2.1 #10），在窗口外松开按键时可能收不到 release。兜底规则：任何新的按下事件到来时，若状态不是 `Idle` / `Pressing`，先归零再处理；窗口 `Unfocused` 时也归零。M3 用 spike 验证 Windows 下 winit 是否自行 `SetCapture`。
- 框选绘制用 `canvas`；命中 = 矩形与行矩形相交 → 索引区间（纯函数，可单测）；Ctrl 追加、Shift 反选等修饰沿用旧版。
- 坐标：手势层上报的 `Point` 是窗口坐标；面板 / 行矩形由视图层换算后一并放进 `UiAction`，reducer 不做布局计算。

### 6.3 拖放

| 场景 | 机制 | 里程碑 |
| :--- | :--- | :--- |
| 内部：面板 → 面板空白 / 文件夹行 / 标签 / 地址栏 | 手势层 + `UiAction::Drop { sources, target, mode }` | M3 |
| 外部拖入（Explorer / Finder / 桌面 → 应用） | `window::events()` 的 `FileHovered` / `FileDropped` / `FilesHoveredLeft` + 当前光标位置做命中 | M3 |
| 拖出到外部程序 | Windows：`rc-platform` 的 OLE `DoDragDrop`，需要 `platform.rs` 拿 HWND；macOS / Linux 维持旧版现状（不支持） | M3（Win） |

- 模式判定沿用旧版：跨面板默认复制，`Shift` = 移动；同面板拖入子文件夹默认移动，`Ctrl` = 复制；拖到标签 = 复制到该标签目录且不切换（锁定标签同样可用）。
- 悬停反馈：文件夹行高亮、标签高亮、地址栏段高亮；列表上下边缘 16px 内自动滚动。
- OLE 拖出会**阻塞主线程**直到放下；必须确认它不会卡住 iced 事件循环（M3 spike，§11 风险 3）。

### 6.4 弹窗、菜单与提示

- root 视图固定为 `stack![ base, gesture_layer?, modal_layer?, toast_layer ]`。
- 弹窗层 = `opaque(弹窗内容)` 外加一层**捕获型 backdrop**：`mouse_area(全屏)` + `.on_press(Noop)` + `.on_right_press(Noop)` + `.on_middle_press(Noop)` + `.interaction(Interaction::Idle)`。press 处理器负责吃掉点击，非 `None` 的 `interaction` 负责让下层失去 hover（§2.1 #4、#6）。**不能**指望"没有处理器就不会穿透"。
- 菜单定位：用 `float`（`translate` 闭包按窗口尺寸夹紧，避免超出屏幕）；键盘导航（↑ ↓ ← → / Enter / Esc / 首字母）在菜单打开时走 `event::listen_with`；SendTo 子菜单作为菜单项的展开状态。
- Windows 原生 Shell 菜单：`platform.rs::native_window_handle()` + `rc_platform::win_shell`（保持旧版的独立 STA 线程模式），结果以 `BackendEvent` 回流。
- Toast：右下角 stack 层；`Task::perform(async { sleep }, …)` 带 token 过期，过期事件带 token，reducer 忽略过期 token。

### 6.5 键盘与输入法

两路通道（§2.1 #3、#7）：

1. **全局快捷键**：`keyboard::listen()`（只有 `Ignored`）→ `ViewEvent::Keyboard` → `keymap::map_key(event, modal_open, active)` → `UiAction`。输入框 / IME 永远优先。
2. **弹窗 / 菜单按键**：`event::listen_with(|event, status, _window| …)`，仅当 `modal.is_open()` 时启用，产出 `UiAction::ModalKey(..)`；解决 `text_input` 捕获 Enter / Esc 后全局通道看不到的问题。

- AltGr：`modifiers.command() && !modifiers.alt()` 才算 Ctrl 组合。
- 键位表：M4 起从 `rc_core::KeymapConfig`（`keymap.toml`）读取；`keymap.rs` 只负责"按键事件 → 绑定名 → `rc_core::keymap::Action` → `UiAction`"。
- IME：中文输入法合成期间 winit 走 IME 通道，`Ignored` 过滤保证不误触快捷键；QuickJump / 快速过滤 / 重命名 / 地址栏都依赖 `text_input` 自身处理合成。**M1 在 Windows 中文输入法下实测**。

### 6.6 异步、取消与节流

- `services::run(effect) -> Task<Message>`：每个 `Effect` 一个 Task；I/O 用 tokio（iced `tokio` feature），阻塞调用包 `tokio::task::spawn_blocking`。
- 三类取消：代数过期（丢弃结果，worker 自然结束）；`Task::abortable` + `Effect::Cancel(WorkerKey)`（搜索等长任务，句柄存在 `App` 里）；协作式 token（传输、算大小）。
- **终态保证**：每个 worker 无论成功 / 失败 / 取消都必须回送终态 `BackendEvent`；队列状态只由终态事件清空（铁律 9）。
- 节流：传输 / 归档进度在 service 侧合并到 ≤ 10 Hz；目录监听沿用 rc-core 的 150 ms 去抖。
- 错误：service 把错误转成结构化错误放进 `BackendEvent`；提示 / 状态栏由 reducer 决定；service 不直接碰 UI。

### 6.7 图标

- `rc_platform::file_icons::{native_icon_cache_key, extract_native_icon}` → `NativeIconData` → `image::Handle::from_rgba`。
- 缓存：`HashMap<key, Handle>` 放在视图态（`App`），LRU 上限约 512。`Handle` 克隆便宜，但**每次 `from_rgba` 都会生成新 id**，会触发重新解码 / 上传，绝不能每帧新建。
- 两阶段：先用内置占位图标（主题色矢量 / 文本），异步补齐原生图标（`BackendEvent::NativeIconReady { key, handle }`，按 key 覆盖，不需要代数）。
- tiny-skia 下图片走 CPU pixmap，缓存命中后只做贴图；PVE 上图标数量是主要内存开销，LRU 上限要做成可配。

### 6.8 订阅

| 订阅 | 来源 | 产出 |
| :--- | :--- | :--- |
| 键盘（全局） | `keyboard::listen()` | `ViewEvent::Keyboard` |
| 键盘（弹窗） | `event::listen_with`（仅弹窗打开时） | `UiAction::ModalKey` |
| 窗口事件 | `window::events()` | 几何持久化、外部拖入、关闭请求、失焦复位手势 |
| 目录监听 | `rc_core::watcher`（notify）→ tokio mpsc → `iced::stream::channel` | `BackendEvent::FsChanged(path)` |
| 传输进度 | `rc_core::transfer` 事件流 | `BackendEvent::Transfer(..)` |
| 单实例 IPC | `SingleInstanceGuard` 的接收端 | `BackendEvent::IncomingInstance(..)` |
| 驱动器变化 | 周期任务（30 s） | `BackendEvent::DrivesLoaded` |

订阅只在需要时存在（`Subscription::none()`），避免空转。

### 6.9 持久化

- `Effect::PersistConfig` / `PersistTabs` / `PersistGeometry` → `services/persist.rs`（沿用 rc-core 的原子写）。
- 去抖：配置变更后 500 ms 合并写；几何在 `Moved` / `Resized` 后 500 ms、以及关闭窗口时各写一次。
- `persist_enabled == false`（`--new-window`，或 IPC 不可用）时全部跳过。

### 6.10 原生窗口桥（`platform.rs`）

- 已有：`native_window_handle() -> Task<Option<isize>>`，通过 `window::oldest().then(|id| window::run(id, …))` 匹配 `RawWindowHandle::{Win32, AppKit, Xlib, Xcb}`。
- 待加（M5）：`show_native_context_menu`、`start_external_drag`、`show_properties`、`bring_to_front`。
- 约束：所有原生调用必须在主线程（`window::run` 的闭包内）；`rc_platform::win_shell` 的 STA 线程模式保持不变。

## 7. 渲染与无 GPU 策略

| `ICED_BACKEND` | 行为（已核实，§2.1 #1） |
| :--- | :--- |
| 未设置 | 先试 wgpu，失败回退 tiny-skia |
| `tiny-skia` | 强制纯 CPU（wgpu 合成器拒绝这个名字） |
| `wgpu` | 只用 wgpu，失败即报错（诊断用） |
| `wgpu,tiny-skia` | 显式顺序 |

- `--software` 或 `RC_SOFTWARE_RENDER` ≠ `0` → `main` 在进入事件循环前 `set_var("ICED_BACKEND", "tiny-skia")`。
- 配置项（M4）：`render_backend = auto | software`；`auto` 时不设置环境变量。
- 启动时用 `iced::system::information()`（需 `sysinfo` feature）把 adapter / backend 写进日志，便于远程排查。
- **PVE 默认策略待 M1 实测**：如果 wgpu 探测在无 GPU 机器上很慢或会崩，就改为"首次启动失败后把 `render_backend = software` 写回配置并提示"（iced 没有公开的"探测有没有可用适配器"API，除非自己建 wgpu instance，不值得）。
- 性能：列表永远虚拟化；进度 ≤ 10 Hz；空闲不重绘（iced 只在消息 / 事件时重绘）；M4 提供"低配视觉"开关（关阴影、半透明、动画）。

## 8. 启动最大化

`window::Settings { maximized: true, .. }` 由 winit 在窗口**可见之前**应用（§2.1 #2），不需要旧 GPUI 版的 `SetWindowPlacement` + 伪造 `VK_MENU` 补丁。**M1 必须在 Windows / RDP 上实测**确认没有"先小窗再放大"。

## 9. 架构铁律

1. **`state/` 不得 import `iced`**。CI：`! grep -rn "iced" crates/rc-ui-iced/src/state`。
2. **所有异步请求必须带 generation / job id**，回包先比对再落地。
3. **加载失败必须清空旧列表**，不能让上一个目录的文件继续可被操作。
4. **弹层 = `opaque` + 捕获型 backdrop**（三个 press 处理器 + 非 `None` 的 `interaction`）；不靠"没有处理器"阻挡穿透；不靠多个 overlay 分层。
5. **替换弹窗 = 先取消旧弹窗的后台任务**，切换集中在 reducer。
6. **快捷键只吃 `Ignored` 事件**；弹窗按键走 `event::listen_with` 双状态通道；输入框 / IME 永远优先。
7. **`Ctrl+Alt` 视为 AltGr**，不触发 `Ctrl+*` 快捷键。
8. **I/O 只在 `services/`（和 `platform.rs`）**；视图函数里禁止同步 I/O。
9. **传输任务结束 / 失败 / panic 都必须回送终态事件**，否则队列永久卡死。
10. **手势期间只有手势层响应鼠标**；手势状态是纯数据、可用单测覆盖；任何按下事件或窗口失焦都能让异常手势复位。
11. **视图函数是纯函数**：不改状态、不做 I/O、不在每帧构造新的 `image::Handle` 或大对象。
12. **一次只改一个层级**：新功能按 `UiAction` / `BackendEvent` → reducer + 单测 → `Effect` → service → view 的顺序落地。

## 10. 测试与 CI

- **纯单测（不需要显示服务器）**：`state/*`（reducer 场景、代数、手势状态机、选择 / 框选区间、拖放模式判定）、`widgets/virtual_list.rs`、`keymap.rs`。
- **service 集成测试**：临时目录夹具（workspace 已有 `tempfile`）+ `tokio::test`；覆盖目录读取失败、取消、进度节流。
- **架构守卫（CI）**：`state/` 不含 `iced`；`cargo tree -p rc-core` 不含 `iced` / `gpui`。
- **平台矩阵**：三端 `cargo check` + `cargo test`；Linux 无显示环境只跑单测，GUI 冒烟靠人工清单（可选 `xvfb` + `--software`）。
- 视图不做单测；每个里程碑的手测清单写在 ROADMAP.md。

## 11. 风险与待验证（spike 清单）

| # | 风险 | 影响 | 验证方式 | 里程碑 |
| :--- | :--- | :--- | :--- | :--- |
| 1 | tiny-skia 下大目录滚动帧率（PVE，2 vCPU） | 核心体验 | 造 10 万行目录，`--software` 实测 | M1 / M2 |
| 2 | 拖出窗口 / 在窗口外释放时丢事件 | 手势卡死 | 状态机自愈 + Windows 实测 | M3 |
| 3 | OLE 拖出、原生 Shell 菜单与 iced 事件循环的线程交互 | 主线程卡死 | 最小 demo 实测 | M3 / M5 |
| 4 | 中文输入法在 `text_input` + 双通道键盘下的行为 | 输入法误触快捷键 | Windows 实测 | M1 |
| 5 | 精简 VM 没有 CJK 字体 | 界面豆腐块 | 查 PVE 模板字体；必要时内置子集字体（OFL） | M1 |
| 6 | 启动最大化在 Windows / RDP 的实际表现 | 启动闪烁 | 实测 | M1 |
| 7 | wgpu 在无 GPU VM 上探测慢或崩溃 | 启动慢 / 崩溃 | `--software` 与默认对比 | M1 |
| 8 | `scrollable` + 超大 spacer 的滚动条 / 滚轮 / Home / End 手感 | 与 TC 差异 | 实测；不行就切方案 B | M2 |
| 9 | 自绘右键菜单的定位、翻转与键盘导航 | 可用性 | 实测 | M4 |

## 12. 旧代码 → 新模块对照（迁移索引）

| 旧 GPUI 位置 | 新位置 |
| :--- | :--- |
| `rc-ui/workspace_view.rs` `RustCommanderWorkspace` 字段 | `state::AppState`（业务）+ `app::App`（视图态） |
| `UiMessage::*`（`workspace_view.rs:332`） | `state::BackendEvent::*` |
| `handle_message` / `drain_messages` | `state::reducer::apply` |
| 键盘处理 / `on_key_down` | `keymap.rs` → `state::reducer::reduce` |
| `reload_pane` / `dir_reload_gen` | `reducer::reload` + `state::generation` |
| `ActiveModal`（`workspace_view.rs:410`） | `state::modal::ModalState` + `view/modals/*` |
| `rc-ui/modals.rs` 各弹窗渲染 | `view/modals/<name>.rs`（每弹窗一个文件） |
| `rc-ui/pane_view.rs` | `view/pane.rs` / `view/file_list.rs` / `view/tab_bar.rs` |
| `rc-ui/theme.rs` `Palette` | `theme.rs` |
| `uniform_list` | `widgets/virtual_list.rs` + `view/file_list.rs` |
| `on_drag` / `on_drop` / `update_marquee_selection` | `state/gesture.rs` + `widgets/gesture_layer.rs` + `widgets/marquee.rs` |
| `sync_drag_feedback` / `recompute_drag_hover_intent` / `handle_drop` | `reducer`（拖放模式用 `rc_core::resolve_drop_intent`） |
| `rc-app/main.rs` | `rc-app-iced/main.rs` |

## 13. 当前工作区状态（如实记录，2026-12-31）

- 分支 `main`，HEAD `c0e86a7`（v0.2.9）。有**未提交**的 v0.2.10 审计修复：36 个文件，+7459 / −1930。
- 这些未提交改动**当前无法编译**，共 3 处错误：
  - `crates/rc-platform/src/single_instance.rs:75` — `E0106`，`make_name` 需要显式生命周期 `<'a>`；
  - `crates/rc-core/src/tabs.rs:358`、`:379` — `E0499`，`close_other_tabs` / `close_tabs_to_right` 在 `self.tabs.drain(..)` 的循环里调用 `self.push_closed_history(tab)`（先收集再统一写入即可）。
- 未跟踪：`crates/rc-ui-iced/`、`crates/rc-app-iced/`（脚手架，从未编译过）、`docs/iced-rewrite/`。
- 建议顺序：先修这 3 处并把 v0.2.10 提交到分支，再开始 iced 工作（ROADMAP M0）。在 M0 完成前，本文与 ROADMAP 只是计划，不构成"可编译"的承诺。

## 14. 开发约定

- 新功能顺序：`UiAction` / `BackendEvent` → reducer + 单测 → `Effect` 执行器 → 视图。
- 单测优先写在 `state/reducer.rs` 的 `tests` 模块；视图不做单测，靠手测清单。
- 运行：`cargo run -p rc-app-iced -- [--software] [路径1] [路径2]`
- 测试：`cargo test -p rc-ui-iced`
- 详细里程碑见 [ROADMAP.md](./ROADMAP.md)。

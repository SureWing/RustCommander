# 多面板分屏详细设计文档（1 / 2 / 3 / 4 分屏）

> **基线提交**：`main` (`b1ba75e`)  
> **状态**：设计待评审（尚未开始改代码）  
> **已确认决策**：
> 1. 多屏下 `F5` / `F6` / `Ctrl+=` / `Ctrl+U` / 右键「打开到对面面板」等「对面面板」语义，统一采用 **`last_active`（上一个活动面板）**。
> 2. **v1 交互**采用 **布局预设切换 + 单面板临时最大化**（不在 v1 暴露任意面板自由分割/关闭按钮），底层直接使用**递归二叉分割树（`PaneNode`）**，未来开放自由分割无需重写渲染引擎或配置格式。

---

## 1. 目标与非目标

### 1.1 目标
- 统一支持 **1 / 2 / 3 / 4 个面板** 的全部常用排布：
  - 单面板（临时最大化当前活动面板，不破坏原布局树）
  - 左右双屏（`Columns2`）
  - 上下双屏（`Rows2`）
  - **上 2 下 1**（`Top2Bottom1`）
  - **上 1 下 2**（`Top1Bottom2`）
  - **2×2 四宫格**（`Quad`）
- 每条分割线拥有**独立比例（`ratio`）**，支持拖拽调整与双击复位为 `0.5`。
- 切换为更少面板的预设（如 4 屏 → 2 屏）时，**不销毁被隐藏面板的状态/标签**（休眠保留），切回后原封恢复。
- 老版 `config.toml`（v0–v3）与 `tabs.toml` 启动时**无损自动迁移**。
- 彻底消除散落在 `RustCommanderWorkspace` 中的 `(left, right)` 二元组字段，根治字段失步隐患。

### 1.2 非目标（v1 不做）
- v1 不提供「在任意面板内右键继续切分 / 任意关闭面板」的自由编辑 UI（底层树模型已预留 `split_leaf` / `remove_leaf` 扩展点）。
- v1 不改变 `keymap.toml` 接线状态（若后续需要自定义键位，单独开 PR 处理）。
- v1 不改变 `rc-vfs` / `rc-platform` 任何接口。

---

## 2. 现有代码基线与改造面核查

已基于 `main` (`b1ba75e`) 实测统计：

### 2.1 可直接复用（零或极少改动）
| 模块 | 位置 | 说明 |
|---|---|---|
| `PaneState` | [`crates/rc-core/src/pane.rs:113`](../crates/rc-core/src/pane.rs#L113) | tabs / entries / cursor / selection / sort / folder_sizes 完全自洽 |
| `PaneTabManager` | [`crates/rc-core/src/tabs.rs:141`](../crates/rc-core/src/tabs.rs#L141) | 每面板独立标签栈与关闭历史 |
| `render_pane(pane: PaneId, ...)` | [`crates/rc-ui/src/workspace_view.rs:4447`](../crates/rc-ui/src/workspace_view.rs#L4447) | 已按 `PaneId` 参数化 |
| `FileDragPayload` | [`crates/rc-ui/src/pane_view.rs:29`](../crates/rc-ui/src/pane_view.rs#L29) | 跨面板拖放已按 `source_pane: PaneId` 参数化 |

### 2.2 必须重构的硬耦合点
| 耦合点 | 出现分布（行数） | 关键位置 |
|---|---|---|
| `PaneId` 类型引用 | **187 行** | `rc-core/src/config.rs`(31), `lib.rs`(1), `pane.rs`(24), `rc-ui/src/modals.rs`(11), `pane_view.rs`(3), `workspace_view.rs`(117) |
| `PaneId::Left` / `PaneId::Right` 字面量 | **108 行** | `config.rs`(28), `pane.rs`(17), `modals.rs`(10), `workspace_view.rs`(53) |
| `DualPaneModel` | 7 处 | [`crates/rc-core/src/pane.rs:418`](../crates/rc-core/src/pane.rs#L418) |
| `SplitLayout` | 30 处 | [`crates/rc-core/src/config.rs:41`](../crates/rc-core/src/config.rs#L41), [`workspace_view.rs:7240-7330`](../crates/rc-ui/src/workspace_view.rs#L7240-L7330), [`modals.rs:1076-1110`](../crates/rc-ui/src/modals.rs#L1076-L1110) |
| `left_columns` / `right_columns` | 24 处 | [`crates/rc-core/src/config.rs:283-284`](../crates/rc-core/src/config.rs#L283-L284) |
| `PersistedTabs` (`left`/`right`) | 5 处 | [`crates/rc-core/src/tabs.rs:131`](../crates/rc-core/src/tabs.rs#L131), [`workspace_view.rs:2014`](../crates/rc-ui/src/workspace_view.rs#L2014) |
| `left_scroll` / `right_scroll` 等 UI 二元组 | 多处 | [`workspace_view.rs:538-616`](../crates/rc-ui/src/workspace_view.rs#L538-L616) |
| `.opposite()` 调用 | 11 处 | `pane.rs`(2), `modals.rs`(4), `workspace_view.rs`(5) |
| `resizing_split` 视口比例计算 | 1 处 | [`workspace_view.rs:7852-7876`](../crates/rc-ui/src/workspace_view.rs#L7852-L7876) |

---

## 3. 布局预设与二叉分割树映射

采用固定的 **4 个逻辑槽位** `PaneId(0)..=PaneId(3)`（对应 UI 显示 `#1`..`#4`；`PaneId(0)` / `PaneId(1)` 兼容旧 `Left` / `Right`）：

```text
1. DualHorizontal (左右)     2. DualVertical (上下)
┌─────────┬─────────┐        ┌───────────────────┐
│   #1    │   #2    │        │        #1         │
│  (P0)   │  (P1)   │        │       (P0)        │
│         │         │        ├───────────────────┤
│         │         │        │        #2         │
│         │         │        │       (P1)        │
└─────────┴─────────┘        └───────────────────┘

3. Top2Bottom1 (上2下1)      4. Top1Bottom2 (上1下2)
┌─────────┬─────────┐        ┌───────────────────┐
│   #1    │   #2    │        │        #1         │
│  (P0)   │  (P1)   │        │       (P0)        │
├─────────┴─────────┤        ├─────────┬─────────┤
│        #3         │        │   #2    │   #3    │
│       (P2)        │        │  (P1)   │  (P2)   │
└───────────────────┘        └─────────┴─────────┘

5. Quad (2×2 四宫格)         6. Maximized (临时最大化)
┌─────────┬─────────┐        ┌───────────────────┐
│   #1    │   #2    │        │                   │
│  (P0)   │  (P1)   │        │   当前 active     │
├─────────┼─────────┤        │   (不销毁树)      │
│   #3    │   #4    │        │                   │
│  (P2)   │  (P3)   │        │                   │
└─────────┴─────────┘        └───────────────────┘
```

### 3.1 分割方向命名约定
> **注意**：为避免与旧 `SplitLayout::Vertical`（左右并排）混淆，新枚举 `SplitDir` 使用**布局主轴语义**（与 CSS Flexbox `flex_row` / `flex_col` 一致），并在注释中写明：
> - `SplitDir::Row`（`flex_row`）：`first` 在左，`second` 在右，中间为竖直分隔条（`cursor_col_resize`）。
> - `SplitDir::Column`（`flex_col`）：`first` 在上，`second` 在下，中间为水平分隔条（`cursor_row_resize`）。

### 3.2 各预设对应的初始树结构
| `LayoutPreset` | `PaneNode` 树结构（分隔条 ID 固定且唯一） | 可见槽位（树序） |
|---|---|---|
| `DualColumns`（左右） | `Split(id=1, Row, 0.5, Leaf(0), Leaf(1))` | `[0, 1]` |
| `DualRows`（上下） | `Split(id=1, Column, 0.5, Leaf(0), Leaf(1))` | `[0, 1]` |
| `Top2Bottom1`（上2下1） | `Split(id=1, Column, 0.5, Split(id=2, Row, 0.5, Leaf(0), Leaf(1)), Leaf(2))` | `[0, 1, 2]` |
| `Top1Bottom2`（上1下2） | `Split(id=1, Column, 0.5, Leaf(0), Split(id=2, Row, 0.5, Leaf(1), Leaf(2)))` | `[0, 1, 2]` |
| `Quad`（2×2 四宫格） | `Split(id=1, Column, 0.5, Split(id=2, Row, 0.5, Leaf(0), Leaf(1)), Split(id=3, Row, 0.5, Leaf(2), Leaf(3)))` | `[0, 1, 2, 3]` |

> **旧 `SplitLayout::Single` 迁移**：映射为 `preset = DualColumns` + `maximized = Some(PaneId(0))`（`layout_tree` 仍是合法双面板树，取消最大化立刻恢复双屏）。

---

## 4. 核心数据结构设计（`rc-core`）

### 4.1 `crates/rc-core/src/pane.rs`

```rust
/// 逻辑面板槽位 ID。v1 预设使用 0..=3；未来自由分割可继续递增分配。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PaneId(pub u32);

impl PaneId {
    pub const SLOT_1: Self = Self(0); // 对应旧 Left
    pub const SLOT_2: Self = Self(1); // 对应旧 Right
    pub const SLOT_3: Self = Self(2);
    pub const SLOT_4: Self = Self(3);

    /// 1-based UI 编号（#1, #2, #3, #4）
    pub fn display_number(self) -> u32 {
        self.0 + 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDir {
    /// 左 | 右（flex_row，竖直分隔条）
    Row,
    /// 上 / 下（flex_col，水平分隔条）
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    #[default]
    DualColumns,
    DualRows,
    Top2Bottom1,
    Top1Bottom2,
    Quad,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaneNode {
    Leaf {
        pane: PaneId,
    },
    Split {
        id: u32,
        dir: SplitDir,
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}
```

**`PaneNode` 必备纯函数（全部可写无 UI 单元测试）：**
- `from_preset(preset: LayoutPreset) -> Self`
- `visible_panes(&self) -> Vec<PaneId>`（前序遍历，保证视觉顺序自然）
- `detect_preset(&self) -> Option<LayoutPreset>`（按树形结构与叶子 ID 匹配，用于设置页高亮）
- `set_ratio(&mut self, split_id: u32, ratio: f32) -> bool`（自动 `clamp_ratio` 到 `0.15..=0.85`，过滤 NaN/Inf）
- `ratio_of(&self, split_id: u32) -> Option<f32>`
- `clamp_ratios(&mut self)`
- `validate(&self) -> bool`（无重复 `PaneId`、无重复 `split.id`、至少 1 个叶子、深度 ≤ 4）
- `sanitize(self) -> Self`（若损坏则回退 `from_preset(LayoutPreset::DualColumns)`）

> **关于 `ratio` 的记忆**：切换预设时，保留每个预设最近一次的树状态（或仅在 `DualColumns`↔`DualRows` 间复用根 `ratio`），这样用户在 2×2 里调好的分隔比例切去 `DualColumns` 再切回来时不会丢。

### 4.2 `PaneTreeModel` 取代 `DualPaneModel`

```rust
#[derive(Debug, Clone)]
pub struct PaneTreeModel {
    /// 所有面板状态（含切到小布局时休眠保留的面板）。
    pub panes: BTreeMap<PaneId, PaneState>,
    /// 当前布局树（v1 由 preset 构造）。
    pub root: PaneNode,
    /// 当前预设（与 root 同步）。
    pub preset: LayoutPreset,
    /// 当前焦点面板（保证存在于 `root.visible_panes()` 中）。
    pub active: PaneId,
    /// 上一个焦点面板（用于 F5/F6/Ctrl+=/Ctrl+U/右键打开到对面）。
    pub last_active: Option<PaneId>,
    /// 临时最大化单个面板（Some 时仅渲染该面板，但不修改 root）。
    pub maximized: Option<PaneId>,
}
```

**关键方法与不变量：**
- `visible_panes(&self) -> Vec<PaneId>`:
  - 若 `self.maximized` 为 `Some(p)` 且 `self.panes.contains_key(&p)`：返回渲染列表 `[p]`，**注意 `target_pane()` 仍可解析到原树中其他面板**（详见 §6.1）。
  - 否则返回 `self.root.visible_panes()`。
- `set_active(&mut self, pane: PaneId)`:
  - 若 `pane == self.active` 或 `!self.panes.contains_key(&pane)`：no-op。
  - 更新 `self.last_active = Some(self.active); self.active = pane;`。
- `target_pane(&self) -> Option<PaneId>`（取代 `active.opposite()`）：
  1. 若 `maximized` 为 `Some(_)`：
     - 返回 `None` 或提示用户“当前处于单面板最大化”（见 §6.1 讨论，推荐：**优先仍解析到 `last_active` 所在的隐藏面板**，这样单面板模式下按 F5/F6 依旧能直接复制/移动到上个面板，保持与旧版 `SplitLayout::Single` 完全一致！）。
  2. 若 `last_active` 是 `Some(p)` 且 `p != active` 且 `p` 在 `root.visible_panes()` 中：返回 `Some(p)`。
  3. 否则取 `root.visible_panes()` 中 `active` 之后的下一个面板（循环回绕）。
  4. 若整棵树仅 1 个可见面板：返回 `None`。
- `target_pane_for(&self, source: PaneId) -> Option<PaneId>`：
  - 若 `source == self.active`，等同 `self.target_pane()`；
  - 否则若 `self.active != source` 且在 `root.visible_panes()` 中，返回 `Some(self.active)`；
  - 否则取树序中 `source` 之后的下一个可见面板。
- `cycle_active(&mut self, delta: isize)`（供 `Tab` / `Shift+Tab`）：
  - 若 `maximized.is_some()`：解除最大化或保持单屏内仅在 `visible_panes` 间切换（建议：`Tab` 在 `root.visible_panes()` 内循环并同步更新 `maximized = Some(next)`，与旧版 `Single` 模式一致！）。
  - 否则在 `root.visible_panes()` 中按 `delta` 移动并调用 `set_active`。
- `apply_preset(&mut self, preset: LayoutPreset, make_pane: impl Fn(PaneId) -> PaneState)`:
  - 更新 `self.preset = preset;` 与 `self.root = PaneNode::from_preset(preset);`；
  - 若 `self.root` 中新出现的 `PaneId` 尚不在 `self.panes` 中，调用 `make_pane(id)` 惰性创建（默认路径取 `active_pane().current_path()` 的父目录或 `VfsPath::Drives` / Home）；
  - 保留 `self.panes` 中不在新树里的休眠面板（**绝不删除标签**）；
  - 校验 `self.active` 仍在 `self.root.visible_panes()` 中，否则重置为第一个可见面板；
  - 校验 `self.last_active` 若等于 `self.active` 或不可见则重新计算；
  - 若切换的是新预设（非临时最大化），清除 `self.maximized = None`。
- `swap_active_with_target(&mut self) -> Option<(PaneId, PaneId)>`（取代 `swap_panes`）：
  - 找到 `(a, b) = (self.active, self.target_pane()?)`；
  - 交换 `self.panes` 中 `a` 和 `b` 的 `PaneState` 值；
  - 返回 `Some((a, b))`，供 UI 同步交换对应 `PaneUiState` 并递增双方 `reload_gen`。
- `pane_mut_all(&mut self)` / `visible_pane_ids(&self)` / `all_pane_ids(&self)`: 方便刷新、监控、过滤与持久化。

> **关于 `swap_panes` 交换的内容**：只交换 `PaneState`（以及 UI 层的 `scroll_handle` / `last_loaded_path` / `pending_select_cursor` / 递增 `reload_gen`），不交换 `PaneId` 在树中的位置，也不交换各自列宽配置（与现行为一致，若后续用户想要列宽随内容交换，可再调整）。

---

## 5. 配置与标签持久化迁移设计

### 5.1 `config.toml`：`AppConfig` v3 → v4

保留旧字段供反序列化迁移（`#[serde(default)]` + `skip_serializing`），新增结构化字段：

```rust
pub const CURRENT_VERSION: u32 = 4;

// 新增字段
pub layout_preset: LayoutPreset,
pub layout_tree: PaneNode,
pub maximized_pane: Option<PaneId>,
/// 按预设保存各自的树比例快照，切换预设再切回时保留用户拖过的比例。
#[serde(default)]
pub layout_preset_trees: BTreeMap<LayoutPreset, PaneNode>,
/// 每面板列配置（替代 left_columns / right_columns）。
#[serde(default)]
pub pane_columns: BTreeMap<PaneId, PaneColumnConfig>,

// 保留为只读兼容迁移源（序列化时跳过）
#[serde(default, skip_serializing)]
pub split_layout: SplitLayout,
#[serde(default, skip_serializing)]
pub split_ratio: f32,
#[serde(default, skip_serializing)]
pub left_columns: PaneColumnConfig,
#[serde(default, skip_serializing)]
pub right_columns: PaneColumnConfig,
```

> **TOML key 注意**：`toml` crate 序列化 `BTreeMap<PaneId, T>` 时，若 `PaneId` 是 newtype `u32`，TOML 要求表键是字符串。建议用 `String` 键或给 `PaneId` 实现自定义序列化 / 使用 `BTreeMap<String, PaneColumnConfig>` 辅助字段，或者直接用 `#[serde(with = "...")]` 将 `PaneId(0)` 序列化为 `"pane_0"` / `"0"`，**必须写 roundtrip 单测确认 `toml::to_string_pretty` + `toml::from_str` 不报错**！

**v3 → v4 迁移规则（`migrate_if_needed`）：**
1. 先按原顺序执行 v0→v2→v3 迁移（确保老配置先拿到 `left_columns` / `right_columns`）。
2. `self.config_version < 4` 时：
   - 列配置迁移：`pane_columns[0] = left_columns.clone()`, `pane_columns[1] = right_columns.clone()`，槽位 `2` / `3` 在首次访问时取 `PaneColumnConfig::default()`（或复制 `pane_columns[0]`，推荐取 `PaneColumnConfig::default()` 并跟随全局 `ext_column_mode`）。
   - 布局迁移：
     - `SplitLayout::Vertical` → `preset = DualColumns`, `tree = Split(1, Row, split_ratio, Leaf(0), Leaf(1))`, `maximized = None`
     - `SplitLayout::Horizontal` → `preset = DualRows`, `tree = Split(1, Column, split_ratio, Leaf(0), Leaf(1))`, `maximized = None`
     - `SplitLayout::Single` → `preset = DualColumns`, `tree = Split(1, Row, split_ratio, Leaf(0), Leaf(1))`, `maximized = Some(PaneId(0))`
   - 写入 `layout_preset_trees.insert(preset, layout_tree.clone())`。
   - `config_version = 4`。
3. `clamp_metrics()` 校验：
   - `layout_tree.sanitize()`；若 `layout_tree` 与 `layout_preset` 不一致，修正 `layout_preset` 或回退 `PaneNode::from_preset(layout_preset)`。
   - `layout_preset_trees` 中每个节点同样 `clamp_ratios()` / 剔除非法条目。
   - `pane_columns` 中每个配置 `dedup_cols` + `clamp_widths`。
   - `maximized_pane` 若不在 `layout_tree.visible_panes()` 中，重置为 `None`。
4. **`set_ext_column_visible` / `set_column_visible`**：遍历 `pane_columns` 中全部已存在槽位（而不仅仅是 `[Left, Right]`），确保新建的 `#3` / `#4` 面板也同步扩展名列模式。

### 5.2 `tabs.toml`：`PersistedTabs` 兼容升级

使用 `#[serde(untagged)]` 或版本字段兼容旧版：

```rust
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedPaneTabs {
    pub active: usize,
    pub tabs: Vec<TabState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PersistedTabsFile {
    V2(PersistedTabsV2),
    Legacy(PersistedTabsLegacy),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedTabsV2 {
    pub version: u32, // = 2
    pub active_pane: PaneId,
    pub last_active_pane: Option<PaneId>,
    /// 包含所有面板（含休眠面板）的标签，避免缩屏后重启丢失标签。
    pub panes: BTreeMap<String, PersistedPaneTabs>, // key: "0", "1", "2", "3"
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedTabsLegacy {
    pub left_active: usize,
    pub right_active: usize,
    pub left: Vec<TabState>,
    pub right: Vec<TabState>,
}
```

- 读取 `Legacy` 时自动转为 `V2 { version: 2, active_pane: PaneId(0), last_active_pane: Some(PaneId(1)), panes: { "0": left, "1": right } }`。
- 写入时始终写 `V2`。
- `persist_state()` 清理 `VirtualList` 时：
  - `live_ids` 收集**所有面板（含休眠面板）**的 `tabs()` + `closed_history()` 及其前后栈；
  - 写入 `tabs.toml` 时过滤掉每个面板中的临时 `VirtualList` 标签（与现逻辑一致）。

> **重要**：若先试跑 `V2` 失败、`Legacy` 也失败，照常走 `load_toml_or_default` 的 `.bak` 回退。注意 `#[serde(untagged)]` 需确保 `V2` 有必填 `version` 字段，避免空表被误解析。

---

## 6. UI 与交互架构设计（`rc-ui`）

### 6.1 收口 per-pane UI 状态：`PaneUiState`

取代 `RustCommanderWorkspace` 里散落的 5 组二元组字段（[`workspace_view.rs:538-616`](../crates/rc-ui/src/workspace_view.rs#L538-L616)）：

```rust
pub(crate) struct PaneUiState {
    pub scroll: UniformListScrollHandle,
    pub last_loaded_path: Option<VfsPath>,
    pub dir_reload_gen: u64,
    pub pending_select_cursor: bool,
}

// 共享几何 bounds，供 canvas probe 写入与拖拽/框选读取
type PaneBoundsMap = Arc<RwLock<HashMap<PaneId, Bounds<Pixels>>>>;
type SplitBoundsMap = Arc<RwLock<HashMap<u32, Bounds<Pixels>>>>;
```

`RustCommanderWorkspace` 字段变化：
- 删除：`left_scroll`, `right_scroll`, `last_loaded_path`, `dir_reload_gen`, `pending_select_cursor`, `pane_list_bounds`, `resizing_split: bool`
- 新增：
  - `pane_ui: HashMap<PaneId, PaneUiState>`
  - `pane_list_bounds: PaneBoundsMap`
  - `split_bounds: SplitBoundsMap`
  - `resizing_split: Option<(u32, SplitDir)>`

好处：
1. 任意 `swap_active_with_target()` 只需 `swap` 两个 `PaneUiState` 条目并各自 `dir_reload_gen += 1`，**不可能再漏掉某个字段**。
2. 任意数量面板（1..N）零特判。

### 6.2 递归渲染与精确分隔条拖拽

```rust
fn render_pane_node(
    &self,
    node: &PaneNode,
    pal: &Palette,
    cx: &mut Context<Self>,
) -> AnyElement {
    match node {
        PaneNode::Leaf { pane } => self.render_pane(*pane, pal, cx).into_any_element(),
        PaneNode::Split { id, dir, ratio, first, second } => {
            let split_id = *id;
            let split_dir = *dir;
            let r = ratio.clamp(0.15, 0.85);
            let first_el = self.render_pane_node(first, pal, cx);
            let second_el = self.render_pane_node(second, pal, cx);
            let divider = self.render_split_divider(split_id, split_dir, pal, cx);
            let bounds_store = self.split_bounds.clone();
            let probe = canvas(
                move |bounds, _w, _cx| {
                    if let Ok(mut g) = bounds_store.write() {
                        g.insert(split_id, bounds);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0();
            // 根据 SplitDir::Row / Column 组合 relative(r) + divider + flex_1()，并叠加 probe
            ...
        }
    }
}
```

**拖拽计算（修复旧版按整个视口算比例的问题）：**
- `on_mouse_move` 中，若 `let Some((split_id, dir)) = this.resizing_split`：
  - 从 `this.split_bounds.read()` 取出**该分隔条所属 `Split` 节点的精确 `bounds`**；
  - `SplitDir::Row`：`new_ratio = (ev.position.x - bounds.left()) / bounds.size.width.max(1.0)`
  - `SplitDir::Column`：`new_ratio = (ev.position.y - bounds.top()) / bounds.size.height.max(1.0)`
  - 调用 `this.model.root.set_ratio(split_id, new_ratio)`，同步更新 `this.config.layout_tree` 与 `this.config.layout_preset_trees`。
- **双击分隔条**：`this.model.root.set_ratio(split_id, 0.5)` + `persist_state()`。
- **渲染顶层**：
  - 每次 `render` 开始或 `apply_preset` 时清掉已不在树里的旧 `split_bounds` 条目，避免悬空 bounds。
  - 若 `let Some(max_pane) = self.model.maximized`，直接渲染 `self.render_pane(max_pane, pal, cx)`（无分隔条）；否则渲染 `self.render_pane_node(&self.model.root, pal, cx)`。
- **防爆尺寸约束**：所有中间容器必须加 `.min_w(px(0.0)).min_h(px(0.0))`（GPUI flex 子项否则可能撑破 2×2 容器导致分隔条错位或内容裁切）。

### 6.3 视觉标识（多屏下不迷路）
- **可见面板 ≥ 3 时**，在每个面板标题栏/地址栏左侧显示小号槽位徽章 `#1` / `#2` / `#3` / `#4`：
  - **活动面板（`active`）**：沿用现有强调色/高亮标题栏样式；
  - **目标面板（`target_pane()`，即 F5/F6 将操作的对象）**：在徽章或右角显示轻量标记（如小箭头 `→` 或淡淡的次强调底色），鼠标悬停提示「F5/F6 目标面板」。
  - **双屏模式（`visible_panes().len() == 2`）**：可隐藏 `#1/#2` 徽章或保持极简，维持现有双屏视觉观感不变。
- **单面板最大化状态**：工具栏/面板标题栏显示「还原分屏」按钮或高亮状态提示，避免用户误以为其他面板丢失。

### 6.4 全部 `.opposite()` 与硬编码双屏点迁移清单

| 原位置 | 原逻辑 | 新逻辑 |
|---|---|---|
| [`workspace_view.rs:1530`](../crates/rc-ui/src/workspace_view.rs#L1530) | 删除后刷 `pane.opposite()` | 遍历 `visible_panes()` 刷新所有 `same_dir` / `inside_deleted` / `VirtualList` 面板 |
| [`workspace_view.rs:3196`](../crates/rc-ui/src/workspace_view.rs#L3196) | 重命名后刷 `pane.opposite()` | 遍历 `visible_panes()` 刷新所有同父目录或 `VirtualList` 面板 |
| [`workspace_view.rs:3253`](../crates/rc-ui/src/workspace_view.rs#L3253) | 新建后刷 `pane.opposite()` | 遍历 `visible_panes()` 刷新所有同父目录面板 |
| [`workspace_view.rs:1342`](../crates/rc-ui/src/workspace_view.rs#L1342) | `DrivesLoaded` 遍历 `[Left, Right]` | 遍历 `model.panes.keys()`（至少所有可见面板） |
| [`workspace_view.rs:1369`](../crates/rc-ui/src/workspace_view.rs#L1369) | `FolderSizeReady` 遍历 `[Left, Right]` | 遍历 `model.panes.keys()` |
| [`workspace_view.rs:1415,1469`](../crates/rc-ui/src/workspace_view.rs#L1415) | 大小统计/重排遍历 `[Left, Right]` | 遍历 `model.panes.keys()` |
| [`workspace_view.rs:1143`](../crates/rc-ui/src/workspace_view.rs#L1143) | `invalidate_folder_sizes_for` | 遍历 `model.panes.keys()` |
| [`workspace_view.rs:1638-1639`](../crates/rc-ui/src/workspace_view.rs#L1638-L1639) | 传输完成刷 Left/Right | 调用 `reload_visible_panes()`（或按源/目标目录精准刷新受影响面板） |
| [`workspace_view.rs:1730-1733`](../crates/rc-ui/src/workspace_view.rs#L1730-L1733) | `FsChanged` 刷 Left/Right | 遍历 `visible_panes()` 刷新匹配 `dir` 的面板 |
| [`workspace_view.rs:1828-1840`](../crates/rc-ui/src/workspace_view.rs#L1828-L1840) | `sync_watched_dirs` 只监听 Left/Right | 收集所有 `visible_panes()` 的本地目录并去重（休眠面板暂不监听，减少句柄开销） |
| [`workspace_view.rs:2846`](../crates/rc-ui/src/workspace_view.rs#L2846) | QuickJump「在对面打开」 | `model.target_pane_for(pane)` |
| [`workspace_view.rs:8295`](../crates/rc-ui/src/workspace_view.rs#L8295) | `Ctrl+=` 同步对面路径 | `model.target_pane_for(pane)` |
| [`workspace_view.rs:8268-8288`](../crates/rc-ui/src/workspace_view.rs#L8268-L8288) | `Ctrl+U` 交换左右 | `swap_active_with_target()` + 交换对应 `PaneUiState` + 双方重发 loading |
| [`workspace_view.rs:8213-8222`](../crates/rc-ui/src/workspace_view.rs#L8213-L8222) | `Ctrl+Left` / `Ctrl+Right` | 双屏下保持原语义（Left←Right / Right←Left）；3–4 屏下语义：`Ctrl+Left` 将 `target` 的光标目录打开到 `active`，或统一改为按 `target` 方向（PR4 与 `F5`/`F6` 对齐并在快捷键页注明） |
| [`workspace_view.rs:8301-8302`](../crates/rc-ui/src/workspace_view.rs#L8301-L8302) | `Ctrl+H` 切隐藏文件 | 遍历 `model.panes.values_mut()` 更新 `show_hidden`，并刷新所有 `visible_panes()` |
| [`workspace_view.rs:7023-7024, 7715-7775`](../crates/rc-ui/src/workspace_view.rs#L7023-L7024) | 菜单/工具栏全局刷新 | 改为 `this.reload_visible_panes()` |
| [`workspace_view.rs:1044-1062`](../crates/rc-ui/src/workspace_view.rs#L1044-L1062) | 冷启动 CLI 路径 | 最多前 4 个路径依次分配给可见面板（超出时在 `active` 新开标签），最后 `reload_visible_panes()`（未加载到的可见面板触发 reload） |
| [`modals.rs:1285, 1815, 2852`](../crates/rc-ui/src/modals.rs#L1285) | 设置修改后刷新 Left/Right | 改为 `this.reload_visible_panes()` |
| [`modals.rs:2238-2360`](../crates/rc-ui/src/modals.rs#L2238-L2360) | 右键菜单 Copy/Move/Open in Opposite | 使用 `this.model.target_pane_for(pane)`；若 `None` 则置灰 |
| [`modals.rs:1210-1216, 2987-2988`](../crates/rc-ui/src/modals.rs#L1210-L2988) | 「左面板 / 右面板」文案 | 双屏沿用「左/右面板」（或统一显示 `面板 #1`..`#4`，推荐统一 `面板 #N` 以避免上 2 下 1 出现歧义） |

### 6.5 布局预设选择器 UI（工具栏 + 设置页）
- **工具栏「分屏」按钮**（[`workspace_view.rs:7063`](../crates/rc-ui/src/workspace_view.rs#L7063)）：
  - 点击弹出轻量下拉/浮层菜单，展示 **5 种预设**（带简明文字 + 小缩略图标或 Unicode 线框图）+「最大化/还原当前面板」选项；
  - 也可通过设置页「分屏模式」分组（[`modals.rs:1076-1110`](../crates/rc-ui/src/modals.rs#L1076-L1110)）切换；
  - 所有预设切换立刻生效、触发新显露面板 `reload_pane`、`sync_watched_dirs()`、`persist_state()`。

### 6.6 快捷键规划
| 快捷键 | 行为 |
|---|---|
| `Tab` / `Shift+Tab` | 按树序正/反向循环 `active` 面板（同步更新 `last_active`） |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 在当前面板内切换标签（不变） |
| `F5` / `F6` | 复制 / 移动到 `target_pane()`（即 `last_active`，并在确认/进度中显示目标路径） |
| `Ctrl+U`（macOS `⌘U`） | 交换 `active` 与 `target_pane()` 的内容 |
| `Ctrl+=`（macOS `⌘=`） | 将 `target_pane()` 导航到 `active` 的当前路径 |
| `Ctrl+1` ~ `Ctrl+4`（macOS `⌘1`~`⌘4`） | 可选增强：直接聚焦对应可见面板（若无冲突） |
| `Ctrl+Shift+M`（macOS `⌘⇧M`） | 切换 `maximized_pane`（最大化当前面板 / 还原分屏树） |

> 提醒：macOS 上 `⌘Tab` 被系统占用，保持现有 `Ctrl+Tab` 约定；`F5`/`F6` 与 `Ctrl+Shift+M` 需在弹窗/输入框聚焦时被正确屏蔽（复用现有 guard）。

---

## 7. 边界情况与风险矩阵

| 边界场景 | 预期行为 |
|---|---|
| 切换到 3/4 屏后切回 2 屏再切回 4 屏 | `#3`/`#4` 面板的标签（含锁定标签）、历史栈、搜索结果引用均保留不丢失 |
| 从 4 屏切回 2 屏时，当前 `active` 是 `#3` | `active` 自动回退到 `#1`（树序首个可见面板），`last_active` 重算为 `#2` |
| 单面板最大化时用户按 `F5` / `F6` | 目标仍解析到 `last_active`（若仍在 `root.visible_panes()` 中）或树序下一面板，行为与旧版 `SplitLayout::Single` 保持一致 |
| 单面板最大化时用户点击某预设 | 自动清除 `maximized = None` 并切换至该预设 |
| 拖拽分隔条时鼠标拖出窗口 / 失焦 / 松开右键 | 复用现有 `ev.pressed_button != Some(MouseButton::Left)` 保护，立即结束 `resizing_split` 并 `persist_state()` |
| 嵌套分隔条尺寸过小 | 每个 `ratio` 强制 clamp 到 `0.15..=0.85`；所有容器加 `.min_w(px(0.0)).min_h(px(0.0))` |
| `config.toml` 中 `layout_tree` 被手工改坏（重复 `PaneId` / 重复 `split.id` / `NaN` 比例） | `PaneNode::sanitize()` 自动修复并回退至合法 `DualColumns` 树，记录 `tracing::warn!` |
| `tabs.toml` 是老版 `{ left_active, right_active, left, right }` | 无损反序列化为 `PersistedTabsLegacy` 并转为 `V2` 内存结构，下次保存升级为 `V2` |
| 面板 `#1` 与 `#3` 打开同一目录，用户在 `#1` 新建/重命名/删除 | `#1` 和 `#3` 同时自动刷新，且 `#2` / `#4` 不受多余 I/O 影响 |
| 面板 `#1` 拖放文件到 `#3` 或 `#4` 空白区/子目录/标签头/面包屑 | 默认跨面板复制（按住 `Shift` 移动，右键弹菜单），逻辑直接复用 `resolve_drop_intent` |
| 休眠面板里的 `VirtualList` 搜索结果标签 | 不触发文件监视，不写入 `tabs.toml`，但 `live_ids` 保留以防切回时结果被误清 |

---

## 8. 分阶段 PR 实施计划

每个 PR 独立可编译、测试全绿、可随时回滚：

| 阶段 | 主要内容 | 涉及 Crate | 风险 |
|---|---|---|---|
| **PR1：核心泛化（行为 100% 不变）** | - `PaneId(u32)`、`SplitDir`、`LayoutPreset`、`PaneNode`、`PaneTreeModel`<br>- `RustCommanderWorkspace` 收口 `PaneUiState`、`PaneBoundsMap`、`SplitBoundsMap`<br>- 全仓替换 `PaneId::Left/Right` 与 `.opposite()`（暂保持默认双屏渲染）<br>- `config.rs` / `tabs.rs` 暂保持兼容读写 | `rc-core`, `rc-ui` | 低（编译器穷尽检查兜底） |
| **PR2：配置与标签迁移** | - `AppConfig` v3 → v4（含 `layout_preset` / `layout_tree` / `layout_preset_trees` / `pane_columns`）<br>- `PersistedTabsFile`（`V2` + `Legacy` 自动迁移）<br>- TOML `PaneId` 键序列化 roundtrip 与损坏回退单测 | `rc-core`, `rc-ui` | 低（纯数据层，可全单测覆盖） |
| **PR3：递归布局渲染 + 精确拖拽 + 预设切换** | - `render_pane_node` 递归渲染与 `canvas` 分隔条 `split_bounds`<br>- 基于节点自身 bounds 的拖拽计算与双击复位<br>- 工具栏分屏预设浮层菜单 + 设置页预设选择器 + `maximized_pane`<br>- `apply_preset` 惰性初始化 `#3`/`#4` 与休眠保留 | `rc-ui`, `rc-core`(i18n) | **中-高（重点验证 2×2 / 上2下1 / 嵌套拖拽 / DPI 缩放 / 框选命中）** |
| **PR4：多屏交互打磨** | - 3–4 屏槽位徽章 `#1..#4` 与 `target_pane()` 目标指示<br>- `Tab` / `Shift+Tab`、`Ctrl+Shift+M`、`Ctrl+1..4`、F5/F6 提示文案完善<br>- 跨所有可见面板的 `sync_watched_dirs` / 刷新 / 拖放回归测试 | `rc-ui`, `rc-core`(i18n) | 低 |

---

## 9. 测试与验收清单

### 9.1 单元测试（`rc-core`）
- [ ] `PaneNode::from_preset` 对 5 种预设均通过 `validate()`，叶子序符合设计表。
- [ ] `PaneNode::set_ratio` / `clamp_ratios` 对越界值、`NaN`、`Inf`、未知 `split_id` 行为正确。
- [ ] `PaneNode::sanitize` 能恢复重复 `PaneId`、重复 `split.id`、过深树。
- [ ] `PaneTreeModel::target_pane` 覆盖：双屏、3/4 屏有 `last_active`、`last_active` 被预设隐藏后回退、单面板最大化场景。
- [ ] `PaneTreeModel::apply_preset` 在 `Quad → DualColumns → Quad` 往返后保留休眠面板状态与标签。
- [ ] `PaneTreeModel::swap_active_with_target` 仅交换状态不破坏树结构。
- [ ] `AppConfig` v0/v2/v3 → v4 迁移单测（包括 `Single` 迁移为 `DualColumns + maximized = Some(0)`、`left_columns`/`right_columns` 迁移、`ext_column_mode` 同步）。
- [ ] `PersistedTabsFile` 读取 Legacy 与 V2 roundtrip 单测（含 TOML 字符串键校验）。

### 9.2 手工验收（Win / macOS / Linux 三端）
- [ ] 5 种预设切换流畅无闪烁，内容不溢出、表头/滚动条/框选矩形在各面板内精准对齐。
- [ ] **上 2 下 1 / 上 1 下 2 / 2×2** 的横纵分隔条独立拖动互不干扰，双击单条分隔条只复位该条。
- [ ] 在 4 屏中锁定 `#3`/`#4` 标签 → 切回双屏 → 重启软件 → 再切回 4 屏，锁定标签完好恢复。
- [ ] 多屏间 `Tab` 轮转、任意两屏互拖复制/移动、`F5`/`F6` 准确落到 `last_active` 目标面板。
- [ ] `#1` 与 `#3` 打开同一目录时，新建/重命名/删除/传输完成后两者同步刷新。
- [ ] 最大化当前面板后按 `F5`/`F6` 或再次切换还原，原布局比例完好无损。
- [ ] `cargo fmt --all --check`、`cargo clippy --all-targets -- -D warnings`、架构守卫（`rc-core` 无 `gpui` 依赖）与 `cargo test` 全绿。

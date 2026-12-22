# cosmic-meta-osd

**按住 Meta，一眼看清工作区、系统状态与正在播放的音乐。**

中文 | [English](README.md)

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![Wayland](https://img.shields.io/badge/Wayland-layer--shell-2ea44f)
![Nix Flake](https://img.shields.io/badge/Nix-flake-5277C3?logo=nixos&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-blue)

<p align="center">
  <img src="docs/screenshot.png" alt="cosmic-meta-osd 截图" width="880" />
</p>

> 纯 Rust、无 GTK / Web 运行时，原生 Wayland layer-shell + wl_shm 绘制；隐藏时几乎零 CPU，所有视觉项都可以热配置。

一个轻量级「按住 Meta 显示系统状态 / 工作区 / 媒体胶囊」Wayland 前端，适用于支持 `wlr-layer-shell` 的合成器。

它只读取后端 [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon) 发布的运行时文件，使用原生 Wayland client、`wl_shm`、`tiny-skia` 和 `cosmic-text` 绘制；不使用 GTK、libcosmic、iced、egui、Cairo、Pango 或 Python。

## 🧩 架构

```text
cosmic-meta-osd-daemon（后端）
  ├── 内置 Rust providers（COSMIC / niri / sway / scroll / Hyprland / mango）
  ├── evdev Meta 监听、desktop/icon 解析与 PNG 图标缓存
  └── 原子写入：
        $XDG_RUNTIME_DIR/cosmic-meta-osd/state.json   # 工作区（含暂存区）+ meta_held + fullscreen
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png
        $XDG_RUNTIME_DIR/cosmic-meta-osd/system.json  # 电池 / 温度 / CPU / 内存 / 网络 / 音量

cosmic-meta-osd（本仓库，Rust workspace）
  ├── crates/osd-core             配置、状态解析、canvas/文字/渐变、widget trait/registry
  ├── crates/widget-system        OSD 左侧圆角正方形系统指标 widget（进度条 + 居中数值）
  ├── crates/workspace-empty      空工作区可点击占位窗口组件（适配 sway/Hyprland 等非动态工作区 WM）
  ├── crates/widget-workspaces    工作区 pill 与应用图标
  ├── crates/widget-separator     垂直分隔线
  ├── crates/widget-media         媒体胶囊：MPRIS、封面时钟、cava 可视化
  ├── crates/widget-clock         顶栏时钟 widget
  ├── crates/widget-network       顶栏网络状态/流量 widget
  ├── crates/widget-volume        顶栏音量 widget
  ├── crates/widget-metrics       顶栏 battery/temperature/cpu/memory widget
  ├── crates/bar-ripple           半透明渐变波纹场：时空衰减、波长拉长、叠加混色
  ├── crates/osd-bar              三段浮动顶栏布局、渲染、波纹触发
  └── crates/cosmic-meta-osd      可执行文件：Wayland layer-shell、inotify、主循环
```

- 媒体元数据由前端通过 MPRIS D-Bus（`org.mpris.MediaPlayer2.Player`）直接读取，不会写进后端 `state.json`。
- 前端不扫描 `.desktop`，也不读取输入设备；工作区（包括暂存区）和图标信息都来自后端运行时文件。暂存区由后端以普通工作区条目的形式提供，仅使用不同的工作区名称，前端使用完全相同的 pill 代码渲染。
- 前端 widget 是 Rust workspace crate，通过 `Widget` trait + `WidgetRegistry` 注册；配置里的 `layout` 数组决定排列顺序。
- cava 只在 OSD 可见、媒体正在播放且可视化开启时启动，隐藏或暂停时立即停止。
- 顶栏和 OSD 共用同一个进程、Wayland 连接、字体/文本缓存和状态监听；未启用的 bar widget 不会实例化，关闭 bar 时不创建任何 bar surface。

## ✨ 功能亮点

- 🖥 **原生 Wayland**：`wlr-layer-shell` 支持上/下/左/右及角落位置，2x 缓冲区渲染
- 🪟 **工作区 pill**：上方可配置的工作区标签（序号 / 名称 / 两者同时）+ 细分隔线，下方更大的去重应用图标（活动高亮、urgent 边框、最小化变暗、`+N` 溢出）；pill 高度自动与媒体胶囊对齐
- 📊 **系统信息 widget**（最左侧圆角正方形）：等间距横向进度条展示电池、温度、CPU、内存，行内居中显示 `前缀 + 数值 + 单位`；显示项、上下顺序、前缀/单位、范围与精度全部可配置
- 🗂 **暂存区**：后端将暂存窗口作为普通工作区（不同名称，默认 `scratch`，可在后端 `backend.json` 配置）写入 `workspaces`；前端直接复用工作区 pill，零特殊代码
- 🎵 **媒体胶囊**（位于 OSD 右侧）：
  - 圆角矩形专辑封面与时钟合并：封面作为表盘，叠加刻度、时针/分针/秒针；无封面或无媒体时回退为圆角矩形时钟表盘（`cover_radius` 可调）
  - 媒体胶囊背景可从专辑封面提取主色并生成渐变（`cover_gradient` 可配置开关、角度、混合比例和透明度；无封面回退纯色）
  - 歌曲标题、歌手、专辑、播放进度条、播放/暂停/停止状态图标
  - 可配置的 cava 音频可视化条（从 cava raw ASCII 子进程非阻塞读取）
  - 无媒体时可选：仅显示圆形时钟、显示占位文字或完全隐藏
  - 所有显示项均可独立开关；可自定义标题/歌手/专辑、进度条、时钟、可视化的颜色与尺寸
  - 封面支持 MPRIS `file://`（本地路径）；远程 `http(s)://` 封面自动回退到时钟表盘
- 🪟 **贴顶浮动 bar**：三个独立的 `overlay` layer-shell 浮动块（左/中/右）+ 透明中心点击热区；可点击圆点作为绝对锚点（`anchor_x`/`anchor_y`）移动时带动整个 bar，左右浮动块用相对边缘的偏移定位，不占窗口空间；显示项、背景透明度、阴影均可配置
- 🌊 **波纹提示**：温度/CPU/内存/电池/网络/音量变化时从对应 widget 发出俯视二维水面波纹：波面随时间与空间扩散、衰减，波长逐渐拉长；波高连续映射到可见光波长形成流动的虹彩渐变，不同组件的波纹相位不同并叠加；只在浮动块内显示
- 🧩 **插件化布局**：Rust workspace crate + `Widget` trait/registry，`layout` + `widgets.<name>` 配置；OSD 内置 `system`、`separator`、`workspaces`、`media`，bar 内置 `clock`、`network`、`volume`、`battery`、`temperature`、`cpu`、`memory`
- ⚡ **热更新**：约 1 秒内热加载 `config.json`；inotify 热加载 `state.json` / `icons.json` / `system.json`
- 🛡 **过期保护**：后端停止刷新 `updated_ms` 超过 3 秒后自动隐藏 OSD
- 所有旧版 `config.json` 字段保持兼容；未写 `layout` 时使用默认布局

## 📦 依赖

- 支持 `zwlr_layer_shell_v1` 和 `wl_shm` 的 Wayland 合成器（COSMIC、niri、sway、scroll、Hyprland 等）
- 正在运行的 [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon)
- 可选的 `cava`（1.0+，用于音频可视化；不在 `PATH` 时自动禁用可视化而不影响其它功能）
- 打包构建需要启用 flakes 的 Nix（也可以直接 `cargo build`）

## 🚀 快速开始（Nix Flake）

```bash
# 构建
nix build github:aoterman12365/cosmic-meta-osd

# 直接从 flake 运行
nix run github:aoterman12365/cosmic-meta-osd

# 或作为 flake input
inputs.cosmic-meta-osd.url = "github:aoterman12365/cosmic-meta-osd";
# 使用 inputs.cosmic-meta-osd.packages.${pkgs.system}.default
```

开发：

```bash
nix develop
cargo build
cargo test
# 从运行时文件和配置渲染一张 PNG，便于不依赖 Wayland 调试界面
cargo run -- --preview /tmp/osd.png
```

## ⚙️ 配置

配置路径：`~/.config/cosmic-meta-osd/config.json`  
可用 `COSMIC_META_OSD_CONFIG=/path/to/config.json` 覆盖。示例见 [`examples/config.json`](examples/config.json)；缺失字段使用默认值。

### 基础 / 旧版兼容字段

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `position` | `top-center` | `top-center`、`top-left`、`top-right`、`bottom-center`、`bottom-left`、`bottom-right` |
| `margin_top` / `margin_bottom` / `margin_left` / `margin_right` | `48` / `48` / `24` / `24` | layer-shell 边距（逻辑像素） |
| `ui_scale` | `1.0` | 整体缩放控件、字体、padding、圆角和图标 |
| `icon_size` | `22` | 图标逻辑尺寸 |
| `max_icons` | `5` | 每个工作区最多显示的图标数（1–16），超出显示 `+N` |
| `font_family` | `Sans` | 字体族（使用 fontconfig / cosmic-text 回退，支持中文） |
| `number_font_size` | `15` | 工作区编号/占位字体大小（逻辑像素） |
| `more_font_size` | `11` | `+N` 字体大小 |
| `padding_x` / `padding_y` | `10` / `8` | OSD 外层 padding |
| `pill_padding_x` / `pill_padding_y` | `10` / `5` | 工作区 pill padding |
| `pill_gap` / `item_gap` | `6` / `5` | widget 间距 / 内部元素间距 |
| `osd_radius` / `pill_radius` | `18` / `13` | 外层 / pill 圆角 |
| `border_width` | `1` | 边框宽度 |
| `minimized_opacity` | `0.45` | 全部窗口最小化时的图标透明度 |
| `meta_hide_delay_ms` | `150` | 松开 Meta 后 OSD 的延迟隐藏时间（毫秒，0–2000），避免瞬态闪烁 |
| `colors.*` | 见示例 | 颜色支持 `#rgb`、`#rrggbb`、`#rrggbbaa`、`rgb()`、`rgba()`、`transparent` |

### 插件布局

```json
"layout": ["system", "separator", "workspaces", "separator", "media"]
```

- 每个数组元素按顺序实例化一个 widget；支持 `name:实例名` 形式（例如 `"separator:2"`），其配置可写在 `widgets["separator:2"]` 或回退到 `widgets.separator`。
- `separator` 是特殊 widget：如果它前面或后面没有可见的非分隔 widget（例如 `media` 以 `hide` 模式隐藏），它会自动折叠，不会留下多余竖线。
- 默认布局为 `["system", "separator", "workspaces", "separator", "media"]`。

### `hot_edge`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `enabled` | `false` | 是否启用热边呼出 Dock（示例和当前配置里为 `true`） |
| `edge` | `top` | 触发热边：`top`、`bottom`、`left`、`right` |
| `size` | `2` | 热边厚度（逻辑像素） |
| `length` | `320` | 热边感应段长度（逻辑像素，居中放置） |
| `hide_delay_ms` | `600` | 鼠标离开 OSD 后的隐藏延迟（毫秒） |

热边显示时 OSD 的 input region 会覆盖整个面板，支持工作区 pill hover 高亮和点击切换；隐藏时不拦截任何输入。点击通过 `$XDG_RUNTIME_DIR/cosmic-meta-osd/control.sock` 发给后端，由后端 provider 转换为对应合成器的工作区切换命令。

### `osd_anchor`

OSD 与 bar 可以各自使用独立绝对锚点，也可以让 OSD 锚点相对 bar 锚点（可点击圆点）定位。OSD 的锚点是其**顶部中心**。省略 `osd_anchor` 时继续使用旧版 `position` + `margin_*` 行为。

```json
"osd_anchor": { "mode": "absolute", "x": "center", "y": 48 }
```

```json
"osd_anchor": { "mode": "bar", "dx": 0, "dy": 38 }
```

- `mode: "absolute"`：`x` 为 `"center"` / `"left"` / `"right"` 或逻辑像素数值，`y` 为顶部中心距屏幕上边缘的逻辑像素。
- `mode: "bar"`（也接受 `"relative"` / `"relative_to_bar"`）：`dx` / `dy` 是 OSD 顶部中心相对 bar 可点击圆点锚点的偏移；移动 bar 锚点时 OSD 跟随。

### `bar`

浮动顶栏与 OSD 共用配置文件和进程。`bar` 启用后创建左/中/右三个独立浮动块，以及一个固定在屏幕水平中心的透明点击热区（点击热区可呼出 OSD，指针离开后延迟隐藏；左右浮动块完全不拦截输入）。

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `enabled` | `false` | 是否启用顶栏（示例配置启用） |
| `hide_on_fullscreen` | `false` | 全屏时是否隐藏；默认保持显示，需要时用户可自行打开 |
| `anchor_x` | `"center"` | 可点击圆点（以及中间浮动块中心）的绝对水平位置：`"center"`、`"left"`、`"right"` 或逻辑像素数值；这是 bar 唯一的绝对水平锚点 |
| `anchor_y` | `12` | 可点击圆点中心距屏幕上边缘的绝对逻辑像素，可为负值；所有浮动块和文字以它为中心一起上下移动，不改变圆角形状 |
| `left_offset` / `right_offset` | `0` / `0` | 左/右浮动块相对左右屏幕边缘的偏移（可负值）；它们与中间块共享 `anchor_y` 作为垂直锚点 |
| `padding_x` / `padding_y` | `8` / `4` | 浮动块内部 padding |
| `gap` | `10` | 同一浮动块内 widget 间距 |
| `radius` | `14` | 浮动块圆角 |
| `border_width` | `0` | 边框宽度；默认无边框 |
| `opacity` | `1.0` | 整体透明度倍率 |
| `background` / `border` | `rgba(18, 19, 24, 0.55)` / `rgba(255, 255, 255, 0.10)` | 浮动块背景/边框颜色 |
| `text_color` | `rgba(255,255,255,0.92)` | bar 文字默认颜色；单个 widget 仍可用 `widgets.<name>.text_color` 覆盖 |
| `edge_feather` / `edge_min_alpha` | `10` / `0.15` | 灵动岛边缘羽化宽度（逻辑像素）和边缘最低背景透明度比例 |
| `meniscus_enabled` / `meniscus_height` / `meniscus_strength` | `true` / `14` / `7` | 顶部刘海/表面张力黏附：当灵动岛越过屏幕上边缘时，只对边缘和阴影轮廓做左右对称的外扩弯月面，不改变内容布局，无重力下垂 |
| `shadow` / `shadow_pad` / `shadow_opacity` | `true` / `10` / `0.24` | 软阴影开关、额外透明边距与透明度 |
| `click_radius` / `dot_opacity` | `11` / `0.12` | 中心点击热区半径与中心小点透明度（0 为几乎不可见） |
| `font_size` | `12` | bar widget 默认字体大小 |
| `left` / `center` / `right` | `["cpu","memory","temperature"]` / `["clock"]` / `["volume","network","battery"]` | 三组 widget 列表；可任意移动或留空，中心点击热区始终存在 |
| `ripple.*` | 见下 | 波纹全局参数（组件可在 `widgets.<name>.ripple` 中单独覆盖） |

`bar.ripple`：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `enabled` | `true` | 是否启用波纹 |
| `max_height` | `15` | 波纹强度/高度尺度（默认 15，越大越明显，允许 0–64） |
| `speed` | `230` | 波前扩散速度（逻辑像素/秒） |
| `initial_wavelength` | `34` | 初始波长 |
| `wavelength_time_growth` | `0.70` | 波长随时间拉长系数（每秒） |
| `wavelength_space_growth` | `0.008` | 波长随距离拉长系数（每逻辑像素） |
| `decay_ms` | `1500` | 时间振幅衰减时间常数（毫秒） |
| `space_decay` | `650` | 空间振幅衰减距离（逻辑像素） |
| `duration_ms` | `4500` | 单次波纹最长存活时间 |
| `stop_fade_ms` | `1200` | 停止前平滑淡出时长（毫秒，20–15000）；使用 smoothstep 阻尼收尾，避免波纹突然消失，也可在组件 `ripple.stop_fade_ms` 单独覆盖 |
| `opacity` | `0.55` | 波纹面整体透明度 |
| `fps` | `30` | 仅有活动波纹时的动画帧率；无波纹时彻底停止动画定时器 |
| `frequency` | `6.8` | 波的时间频率（Hz）；相位按 `k·r − 2π·f·t` 流动，和空间波长共同决定外扩速度 |
| `wavelength_min_nm` / `wavelength_max_nm` | `410` / `690` | 波高映射到的可见光波长范围（nm，380–780），波高在范围内连续变化 |
| `cross_islands` | `true` | 波纹是否允许跨越空隙传播到其他浮动块；关闭后只显示在发出该波的浮动块内 |

bar widget 配置放在 `widgets.<name>`，与 OSD widget 共用同一配置表。默认只显示数值和单位，不显示名称前缀；`prefix` / `suffix` 可按需自定义：

```json
"widgets": {
  "clock": { "format": "%H:%M" },
  "network": { "wifi_label": "WLAN", "ethernet_label": "ETH", "offline_label": "OFF", "show_rate": false },
  "volume": { "prefix": "", "suffix": "%" },
  "battery": { "prefix": "", "suffix": "%" },
  "temperature": { "prefix": "", "suffix": "°C" },
  "cpu": { "prefix": "", "suffix": "%" },
  "memory": { "prefix": "", "suffix": "%" }
}
```

- `clock`：`format` 支持 `strftime` 风格（`%H:%M`、`%S` 等）；`%S` 时按秒刷新，否则按分钟刷新。
- `network`：默认只绘制 wifi 伞形信号图标（`show_label=false`），不再显示 `WLAN` 文字；可用 `show_label=true` 恢复文字，或配置 `wifi_label` / `ethernet_label` / `other_label` / `offline_label` / `unavailable_label`、`show_rate`、`rate_suffix`、`prefix` / `suffix`、`font_size`、`text_color`。
- `volume`：`prefix` / `suffix`、`muted_label`、`unavailable_label`、`font_size`、`text_color`。
- `battery` / `temperature` / `cpu` / `memory`：`prefix` / `suffix`、`min` / `max`、`decimals`、`font_size`、`text_color`。
- 每个会变化的信息 widget 可写 `ripple` 子对象，单独覆盖波纹参数：`enabled`、`color_low`、`color_high`、`color`、`delta`、`high`、`low`、`cooldown_ms`、`rate_threshold`、`speed`、`wavelength`、`frequency`、`decay_ms`、`space_decay`、`duration_ms`、`stop_fade_ms`、`wavelength_min_nm` / `wavelength_max_nm`（或 `spectrum_min_nm` / `spectrum_max_nm`）、`wavelength_time_growth`、`wavelength_space_growth`、`cross_islands`，以及兼容的 `speed_scale` / `wavelength_scale` / `decay_scale`。默认颜色分别为网络蓝、音量紫、电池绿、温度橙、CPU 青、内存紫；波纹是俯视二维圆形扩散波面，高度连续映射到光谱颜色，叠加时按颜色混合。

手动触发某个组件的波纹（测试用）：

```bash
cosmic-meta-osd --trigger-ripple cpu
cosmic-meta-osd --trigger-ripple temperature --ripple-amplitude 1.2
```

也支持直接写入前端在 runtime 目录创建的 `ripple.sock`（权限 `0600`）：

```bash
printf 'cpu\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock
printf '{"widget":"cpu","amplitude":1.0}\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock
```

支持 `cpu`、`memory`/`mem`、`temperature`/`temp`、`battery`/`bat`、`network`/`net`、`volume`/`vol`；会使用该 widget 配置的颜色和波纹参数。

### `widgets.system`

位于布局中的最左侧，渲染为圆角正方形；内部按 `items` 配置顺序从上到下等间距排列横向进度条，每行居中叠加数值文字。

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `size` | `68` | 正方形边长（逻辑像素，按 `ui_scale` 缩放） |
| `padding` | `5` | 正方形内边距 |
| `row_gap` | `2.5` | 行间距 |
| `row_radius` | `3` | 每行进度条圆角 |
| `font_size` | `10` | 行内数值字体大小 |
| `radius` | 跟随 `pill_radius` | 正方形圆角半径 |
| `background` / `track_color` / `fill_color` / `text_color` | 跟随主题 | 可选颜色覆盖；默认背景 `colors.pill`、轨道白色 10%、填充为 62% 的 `colors.pill_active`、文字 `colors.text` |
| `items` | 电池/温度/CPU/内存 | 有序数组；顺序即从上到下顺序，删除或留空则隐藏对应行 |

每个 item 字段：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `metric` | 必填 | `battery`、`temperature`、`cpu`、`memory` |
| `prefix` | `B` / `T` / `C` / `M` | 数值前显示的字符，可设为空字符串 |
| `suffix` | `%` / `°C` / `%` / `%` | 数值后显示的单位，可设为空字符串 |
| `min` / `max` | `0`–`100`；温度 `20`–`100` | 进度条映射范围 |
| `decimals` | `0` | 数值小数位（0–3） |

数据来自后端 `system.json`；超过 5 秒未更新或对应硬件不可用时该行显示 `--` 且进度条为空。

### `widgets.workspaces`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `icon_scale` | `1.6` | 工作区应用图标相对根配置 `icon_size` 的放大倍数 |
| `number_gap` | `2` | 工作区编号与图标行之间的垂直间距（逻辑像素） |
| `divider_offset` | `0` | 细分隔线的垂直偏移（逻辑像素，负值上移；当前配置用 `-6.4` 对齐系统电池条下边缘） |
| `number_offset` | `0` | 工作区编号的额外垂直偏移（逻辑像素，负值上移；当前配置用 `-3.5` 把编号上移） |
| `label_mode` | `name` | 工作区顶部显示内容：`index`（序号）、`name`（名称）、`both`（两者同时；名称与序号相同时只显示一次） |
| `label_separator` | `" "` | `label_mode=both` 时序号与名称之间的分隔符 |
| `empty_workspace.enabled` | `true` | 是否在空工作区显示可点击的空窗口占位组件；关闭后空工作区不显示占位 |
| `empty_workspace.bg_color` / `border_color` | 未设置 | 空窗口竖向胶囊占位组件的背景/边框颜色覆盖 |
| `focus_bg_color` | `rgba(161, 192, 235, 0.24)` | 聚焦窗口图标的高亮背景色（默认匹配 COSMIC 主题蓝色 `#A1C0EB`），支持所有颜色格式 |
| `focus_border_color` | `#a1c0eb` | 聚焦窗口图标的高亮边框色 |
| `show_divider` | `true` | 在编号与图标之间绘制一条细横线 |
| `divider_width` | `0.5` | 细线宽度（逻辑像素） |
| `divider_alpha` | `0.24` | 细线透明度 |
| `divider_color` | 未设置 | 细线颜色覆盖（默认跟随当前 pill 的文字颜色与 `divider_alpha`） |

工作区 pill 采用「上编号、下图标」的纵向排布：编号贴近顶部，图标行占据剩余更多垂直空间；有媒体胶囊时 pill 会拉伸到与胶囊同高。建议把后端 `backend.json` 的 `icon_px` 设为 `96` 或更高，以匹配放大后的图标。

### `widgets.separator`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `spacing` | `9` | 分隔线占用的逻辑宽度 |
| `line_width` | `1` | 竖线宽度 |
| `height_fraction` | `0.56` | 竖线高度占内容高度的比例 |
| `alpha` | `0.55` | 线条透明度系数 |
| `color` | 未设置 | 可选颜色覆盖；默认使用 `colors.border` 并提升到可见透明度 |

### `widgets.media`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `width` | `270` | 媒体胶囊总宽度（逻辑像素，包含 padding） |
| `padding_x` / `padding_y` | `10` / `8` | 胶囊内边距 |
| `gap` | `10` | 封面、文字列、可视化列之间的间距 |
| `clock_size` | `48` | 封面时钟区域尺寸（逻辑像素，圆角正方形） |
| `cover_radius` | `10` | 封面/时钟表盘圆角半径（逻辑像素） |
| `row_gap` | `4` | 文字/进度条行间距 |
| `show_clock` | `true` | 是否在圆形表盘上绘制刻度与指针 |
| `show_cover` | `true` | 是否显示专辑封面（关闭后使用纯色圆形表盘） |
| `show_title` / `show_artist` / `show_album` | `true` / `true` / `false` | 是否显示标题 / 歌手 / 专辑 |
| `show_progress` | `true` | 是否显示播放进度条 |
| `show_status` | `true` | 是否显示播放/暂停/停止状态图标 |
| `show_when_no_media` | `true` | 无媒体时是否仍显示媒体胶囊；设为 `false` 则隐藏 |
| `no_media_mode` | `clock` | 无媒体行为：`clock`（默认，回退为圆形时钟；无占位文字时缩成仅时钟胶囊）、`placeholder`（显示占位文字）、`hide`（完全隐藏） |
| `placeholder_title` / `placeholder_artist` | `""` / `""` | 无媒体或 `clock`/`placeholder` 模式下的占位文字 |
| `title_font_size` / `artist_font_size` / `album_font_size` | `13.5` / `11.5` / `10.5` | 字体大小 |
| `title_color` / `artist_color` / `album_color` | 未设置 | 可选颜色覆盖 |
| `progress_height` | `3` | 进度条高度 |
| `progress_color` | `colors.pill_active` | 进度条填充颜色 |
| `clock.show_ticks` / `clock.show_hands` / `clock.show_second_hand` | `true` | 时钟刻度 / 指针 / 秒针开关 |
| `clock.face_color` / `clock.hand_color` / `clock.second_color` / `clock.tick_color` / `clock.cover_overlay` | 未设置 | 表盘/指针/秒针/刻度/封面上遮罩的颜色覆盖 |
| `cover_gradient.enabled` | `true` | 从封面提取主色生成胶囊背景渐变；无封面或加载失败回退纯色 |
| `cover_gradient.angle` | `135` | 渐变方向角度（度，0 为从左到右） |
| `cover_gradient.mix` | `0.42` | 提取色与基础深色背景的混合比例（0 保留原色，1 完全混合） |
| `cover_gradient.opacity` | `0.92` | 渐变层透明度 |
| `visualizer.enabled` | `true` | 也兼容顶层 `show_visualizer` |
| `visualizer.bars` | `12` | 可视化条数量（1–64，同时用于 cava 的 `bars`） |
| `visualizer.width` / `height` / `gap` | `48` / `36` / `2` | 可视化列逻辑尺寸与条间距 |
| `visualizer.color` | `colors.pill_active` | 可视化条颜色 |
| `visualizer.show_when_paused` | `true` | 暂停时是否仍显示静止的基线；`false` 时暂停隐藏可视化条 |
| `visualizer.cava_path` | `cava` | cava 可执行文件路径 |
| `visualizer.framerate` | `30` | cava 刷新率 |
| `visualizer.sensitivity` | `100` | cava 灵敏度百分比（cava 语法，100 为默认，200 为两倍） |
| `visualizer.input_method` / `visualizer.input_source` | `pipewire` / `auto` | cava 输入方式；PipeWire 异常时可改为 `pulse` / `auto` |

如果 `show_title`、`show_artist`、`show_album`、`show_progress`、`show_status` 全部关闭（且保持 `show_album=false`），会移除文字列，胶囊自动收缩为封面时钟 + 可视化列（若启用）。

cava 子进程生成的临时配置写入 `$XDG_RUNTIME_DIR/cosmic-meta-osd/cava-<pid>.conf`，退出时清理。只有 OSD 可见、MPRIS 状态为 Playing 且 `visualizer.enabled=true` 时才会运行；OSD 隐藏或暂停时立即杀掉子进程，不占用后台资源。

## 📡 运行时协议

前端读取后端写入的：

- `$XDG_RUNTIME_DIR/cosmic-meta-osd/state.json`：`meta_held`、`fullscreen`、`updated_ms`（`CLOCK_MONOTONIC` 毫秒）、`workspaces[]`（暂存区由后端作为带名称的工作区加入其中）
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json`：`icon_px`、`theme`、`icons{app_id: PNG 绝对路径}`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png`：预渲染图标
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/system.json`：`battery` / `temperature` / `cpu` / `memory` / `network` / `volume` 系统指标及 `updated_ms`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/control.sock`：前端 → 后端的 Unix socket 动作通道（使用 `focus_window`、`refresh`、`activate_workspace`、`set_interests`）
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock`：前端监听的手动波纹触发通道（纯文本组件名或 JSON `{"widget":"cpu","amplitude":1.0}`）

可用 `COSMIC_META_OSD_RUNTIME_DIR=/tmp/...` 覆盖 runtime 目录。`updated_ms` 超过 3 秒未更新即视为 stale 并隐藏 OSD。

### UI 快速迭代实验场

波纹、光谱、边缘羽化、阴影和波源偏移可以用 `tools/ripple-lab` 在浏览器里实时调参，不影响正在运行的真实 bar：

```bash
./tools/ripple-lab/run.sh
```

详见 [`tools/ripple-lab/README.md`](tools/ripple-lab/README.md)。

## 🔍 调试

```bash
# 查看当前状态文件
cosmic-meta-osd --print-state

# 详细日志
cosmic-meta-osd -v

# 用当前配置/状态/图标渲染 PNG（不需要 Wayland）
cosmic-meta-osd --preview /tmp/osd.png
```

## 📄 许可证

MIT — 见 [LICENSE](LICENSE)。

---

> 🤖 本项目的代码由 AI 生成。

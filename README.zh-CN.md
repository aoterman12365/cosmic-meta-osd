# cosmic-meta-osd

中文 | [English](README.md)

一个轻量级的「按住 Meta 显示工作区图标 OSD」Wayland 前端，适用于支持 `wlr-layer-shell` 的合成器。

它在按住 Meta 时渲染一个顶部居中（位置可配置）的工作区 pill 与应用图标浮层。它与后端状态采集完全解耦：配套守护进程 [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon) 负责监听合成器和输入设备，并写入两个只读运行时文件；本前端只读取文件并绘制。

不使用 GTK、不使用 Python、不依赖 Rust 运行时，只依赖 Wayland client + Cairo/Pango + `json-c`。

## 架构

```text
cosmic-meta-osd-daemon
  ├── provider 插件（COSMIC / niri / sway / scroll / Hyprland / mango）
  ├── 监听 evdev 的 Meta 按下/松开
  ├── 解析 .desktop 与图标主题
  └── 原子写入：
        $XDG_RUNTIME_DIR/cosmic-meta-osd/state.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png
                    │  (inotify + 原子 rename)
                    ▼
cosmic-meta-osd（本仓库）
  └── 只读这些文件，用 Cairo/Pango 绘制 layer-shell OSD
```

前端不连接 compositor 的工作区协议，不扫描 `.desktop`，也不打开输入设备；所有数据都来自 `cosmic-meta-osd-daemon` 维护的状态文件。

## 功能

- 通过 `wlr-layer-shell` 支持上/下/左/右及角落位置
- 圆角工作区 pill：工作区编号 + 去重后的应用图标
- 活动工作区高亮、urgent 工作区边框、最小化窗口图标变暗
- 图标超过 `max_icons` 时显示 `+N`
- 约 1 秒内热加载 `config.json`
- 通过 runtime 目录 inotify 热更新状态和图标
- 后端停止更新 `updated_ms` 后自动隐藏（过期保护）
- 可配置颜色（`#rgb`、`#rrggbb`、`#rrggbbaa`、`rgb()`、`rgba()`、`transparent`）、尺寸、间距、字体、透明度和位置

## 依赖

- 支持 `zwlr_layer_shell_v1`（`wlr-layer-shell-unstable-v1`）和 `wl_shm` 的 Wayland 合成器（COSMIC、niri、sway、scroll、Hyprland 等）
- 正在运行的 `cosmic-meta-osd-daemon`：https://github.com/aoterman12365/cosmic-meta-osd-daemon
- 打包构建需要启用 flakes 的 Nix（也可以手动编译）

## 使用 Nix flake

```bash
# 构建
nix build github:aoterman12365/cosmic-meta-osd

# 直接从 flake 运行
nix run github:aoterman12365/cosmic-meta-osd

# 或作为 flake input
inputs.cosmic-meta-osd.url = "github:aoterman12365/cosmic-meta-osd";
# 然后使用 inputs.cosmic-meta-osd.packages.${pkgs.system}.default
```

## 配置

配置路径：`~/.config/cosmic-meta-osd/config.json`  
可用 `COSMIC_META_OSD_CONFIG=/path/to/config.json` 覆盖。

示例见 [`examples/config.json`](examples/config.json)，缺失字段会使用默认值。

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `position` | `top-center` | `top-center`、`top-left`、`top-right`、`bottom-center`、`bottom-left`、`bottom-right` |
| `margin_top` / `margin_bottom` / `margin_left` / `margin_right` | `48` / `48` / `24` / `24` | layer-shell 边距（逻辑像素） |
| `ui_scale` | `1.0` | 整体缩放控件、字体、padding、圆角和图标 |
| `icon_size` | `22` | 图标逻辑尺寸 |
| `max_icons` | `5` | 每个工作区最多显示的图标数（1–16），超出显示 `+N` |
| `font_family` | `Sans` | Pango 字体族 |
| `number_font_size` | `15` | 工作区编号/占位字体大小（px） |
| `more_font_size` | `11` | `+N` 字体大小（px） |
| `padding_x` / `padding_y` | `10` / `8` | OSD 外层 padding |
| `pill_padding_x` / `pill_padding_y` | `10` / `5` | 工作区 pill padding |
| `pill_gap` / `item_gap` | `6` / `5` | pill 间距 / 内部元素间距 |
| `osd_radius` / `pill_radius` | `18` / `13` | 外层 / pill 圆角 |
| `border_width` | `1` | 边框宽度 |
| `minimized_opacity` | `0.45` | 全部窗口最小化时的图标透明度 |
| `colors.background` | `rgba(18, 19, 24, 0.88)` | OSD 背景 |
| `colors.border` | `rgba(255, 255, 255, 0.10)` | OSD 边框 |
| `colors.pill` | `rgba(255, 255, 255, 0.08)` | 非活动 pill 填充 |
| `colors.pill_border` | `rgba(255, 255, 255, 0.04)` | 非活动 pill 边框 |
| `colors.pill_active` | `#a1c0eb` | 活动 pill 填充 |
| `colors.pill_active_border` | `rgba(255, 255, 255, 0.30)` | 活动 pill 边框 |
| `colors.urgent` | `#e06c75` | urgent pill 边框 |
| `colors.text` | `rgba(255, 255, 255, 0.92)` | 非活动文字 |
| `colors.text_active` | `#12141a` | 活动 pill 文字 |

> 如果明显增大 `icon_size` / `ui_scale`，建议同时增大后端配置 `~/.config/cosmic-meta-osd/backend.json` 中的 `icon_px`，避免预渲染 PNG 放大模糊。

## 运行时文件（只读约定）

前端读取：

- `$XDG_RUNTIME_DIR/cosmic-meta-osd/state.json`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json`
- `icons.json` 中引用的 PNG 文件

测试时可用 `COSMIC_META_OSD_RUNTIME_DIR=/tmp/...` 覆盖 runtime 目录。

前端使用的 `state.json` 字段：

```json
{
  "version": 1,
  "seq": 42,
  "updated_ms": 10979378,
  "compositor": "cosmic",
  "meta_held": true,
  "workspaces": [
    {
      "id": 1,
      "name": "1",
      "active": true,
      "urgent": false,
      "hidden": false,
      "windows": [
        {
          "app_id": "foot",
          "title": "...",
          "minimized": false,
          "maximized": false,
          "activated": true,
          "sticky": false
        }
      ]
    }
  ]
}
```

`icons.json` 把 `app_id` 映射到后端预渲染的 PNG 路径：

```json
{
  "version": 1,
  "icon_px": 64,
  "theme": "Papirus-Dark",
  "icons": {
    "foot": "/run/user/1000/cosmic-meta-osd/icons/icon-1234abcd.png"
  }
}
```

## systemd 用户服务

示例见 [`examples/cosmic-meta-osd.service`](examples/cosmic-meta-osd.service)。通常前端和守护进程都在 `graphical-session.target` 上启动，并设置 `ConditionEnvironment=WAYLAND_DISPLAY`。

## 调试

```bash
cosmic-meta-osd -v
cosmic-meta-osd --print-state
```

## 许可证

MIT — 见 [LICENSE](LICENSE)。

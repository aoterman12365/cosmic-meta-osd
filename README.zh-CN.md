# meta-shell

**按住 Meta，一眼看清工作区、系统状态与正在播放的音乐。**

中文 | [English](README.md)

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![Wayland](https://img.shields.io/badge/Wayland-layer--shell-2ea44f)
![Nix Flake](https://img.shields.io/badge/Nix-flake-5277C3?logo=nixos&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-blue)

<p align="center">
  <img src="docs/screenshot.png" alt="meta-shell 截图" width="880" />
</p>

一个面向支持 `wlr-layer-shell` 合成器的轻量 Rust Wayland 前端。同一个前端进程同时承载：按住 Meta 显示的 OSD、顶部中心岛 bar、屏幕顶部的指标进度条。

[`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon) 中的后端服务**只发布语义数据**。所有视觉结构、尺寸、字体、颜色、状态样式、布局都定义在静态模板和主题里。前端加载/编译一次模板，绑定运行时数据，再通过 [`meta-ui`](crates/meta-ui) 布局渲染。

## 🧩 架构

```text
meta-shell-daemon（只发布语义数据）
  ├── meta-shell-workspaces  按 WM 拆分的 provider 程序 + evdev Meta -> state.json, icons.json, data-workspaces.json
  ├── meta-shell-system      指标 + 网络 + flags -> data-system.json
  ├── meta-shell-tray        StatusNotifierItem 列表 -> data-tray.json, tray/
  └── meta-shell-media       MPRIS 元数据/状态/取色 -> data-media.json

meta-shell（本仓库）
  ├── crates/meta-gfx             canvas、文字、颜色和图片绘制原语
  ├── crates/meta-ui              静态模板编译器 + 声明式 UI 运行时
  └── crates/meta-shell           可执行文件：Wayland layer-shell 宿主、配置/状态、inotify、模板解释器
```

旧独立 top-bars 渲染器已经从本 workspace 移出，单独归档在：https://github.com/aoterman12365/meta-shell-top-bars

## 🧱 静态 UI 与语义数据边界

目标是严格分离：

- **静态（模板/主题）**：布局、宽高、padding、gap、字体、颜色、渐变、圆角、状态样式、action、surface 元数据、指标 min/max/前后缀格式。
- **动态（运行时数据）**：数值、布尔状态、文本、列表、图标/封面路径、workspace/window ID、播放状态、封面提取的原始 palette、visualizer 数值。
- **前端**：泛化的模板编译器/解释器、泛化的 hosted surface 生命周期与 Wayland 渲染。Rust 里不再硬编码具体 hosted surface 名字。

### 模板管线

```text
examples/ui-source.json
  └─ meta-ui-compile
      └─ examples/ui-template.json（同时作为内置 fallback）
```

`ui-source.json` 支持：

- 组件 `components` 与编译期 `$ref` 展开、循环引用检测
- `$bind` 数据绑定与作用域局部变量
- `$repeat` 静态 `limit`、`$if` / `$if {then, else}`
- 通用 helper：`$not`、`$nonempty`、`$eq`、`$bits`、`$first_upper`、`$format`、`$overflow_count`、`$overflow_text`、`$gradient`
- 自动提取每个 surface 的数据依赖
- surface 宿主元数据：`surface.namespace`、`layer`、`anchor`、`margin`、`exclusive_zone`、`input`
- 节点类型：`Row`、`Column`、`Stack`、`Grid`、`Panel`、`Text`、`Image`、`Rectangle`、`Bar`、`Dots`、`Clock`、`Levels`、`Spacer`

当前 `examples/ui-source.json` 中的 surface：

```text
osd         按住 Meta 的 OSD（system / workspaces / tray / media 组件）
bar.center  悬浮中心岛 bar
top-bars    顶部指标进度条（surface 元数据 + Row 组合 Dots/Bar）
```

`top-bars` 完全由模板声明。前端扫描模板里所有带 `surface` 元数据的 hosted surface，按 `namespace/layer/anchor/margin/exclusive_zone/input` 通用创建 layer surface；以后增加类似顶部条/角标的面板，只需要改模板配置。

编译并安装模板：

```bash
cd ~/mynixos/nixos
# 修改 examples/ui-source.json 之后
cargo run -p meta-ui --bin meta-ui-compile -- \
  examples/ui-source.json examples/ui-template.json
cp examples/ui-template.json ~/.config/meta-shell/ui-template.json
```

前端监听 `~/.config/meta-shell/ui-template.json` 并热更新。

### 动态数据文件

默认 runtime 目录：`$XDG_RUNTIME_DIR/meta-shell`

- `state.json`：后端 workspace/window 快照 + `meta_held` / `fullscreen`
- `icons.json` + `icons/icon-*.png`：应用图标缓存
- `data-system.json`：`metrics.{cpu,memory,battery,temperature}.{available,value}`、`network.{available,connected,kind}`、`flags.{microphone,notifications,volume}`
- `data-workspaces.json`：`items[{id,index,name,label,active,urgent,windows[{id,app_id,icon,minimized,focused}]}]`、`bar.label`
- `data-tray.json`：`items[{id,title,status,icon}]`
- `data-media.json`：`has_media`、`title`、`artist`、`album`、`status`、`art_path`、`has_cover`、`palette`、`progress`、`visualizer`
- `workspaces.sock`：前端 → workspace 服务（`activate_workspace`、`focus_window`、`refresh`）

静态配置/主题文件在 `~/.config/meta-shell/`：

- `ui-template.json`：编译后的 UI 模板
- `theme.json`：颜色、命名样式、九宫格 skin
- `config.json`：前端仍使用的宿主位置设置（bar 锚点、OSD 位置、hot edge、交互时序）

## ✨ 功能特点

- **单前端进程**承载 OSD、中心岛 bar、顶部进度条
- **模板编译 UI**：嵌套组件编译期展开，运行期只绑定数据
- **通用 hosted surface**：surface 元数据由模板声明，不按具体组件硬编码
- **静态状态样式**：focused / urgent / minimized / attention / offline / playing 等状态由模板根据语义布尔值选择
- **只有内容派生颜色动态**：媒体渐变只接收封面的原始 palette，角度/mix/opacity/base 都是静态配置
- **热更新**：模板/主题配置受监听；`data-*.json` 通过 inotify 更新
- **Cava 可视化**：后端 `meta-shell-media` 运行 cava、平滑归一化数值并发布 `visualizer[]`，模板用 `Levels` 渲染
- **按依赖刷新**：`data-*` 更新只标记模板 `dependencies` 引用了该命名空间的 surface
- **暂缓项**：过渡动画、hover 高亮

## 📦 依赖

- 支持 `zwlr_layer_shell_v1` 与 `wl_shm` 的 Wayland 合成器
- 正在运行的 [`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon) 服务：`meta-shell-workspaces`、`meta-shell-system`、`meta-shell-tray`、`meta-shell-media`
- 打包构建需要 Nix flake，也可以直接 Cargo 构建

## 🚀 构建与运行

```bash
cd ~/mynixos/nixos

# 只求值
nix flake check --no-build

# 构建 home 配置但不激活
home-manager build --flake .#hi --no-out-link

# 激活
home-manager switch --flake .#hi
```

直接 Cargo 检查/测试：

```bash
cargo check --workspace --all-targets
cargo test --workspace
```

## 📡 运行时与调试

```bash
# 查看 state.json
meta-shell --print-state

# 详细日志
meta-shell -v

# 用当前 OSD 数据渲染 PNG（不需要 Wayland）
meta-shell --preview /tmp/osd.png
```

可用 `META_SHELL_RUNTIME_DIR` / `META_SHELL_CONFIG` 覆盖运行时和配置文件路径。

## 📚 文档

- [设计概要](docs/design.md)
- [`meta-ui` 运行时与模板参考](crates/meta-ui/README.md)
- [`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon)

## 📄 许可证

MIT — 见 [LICENSE](LICENSE)。

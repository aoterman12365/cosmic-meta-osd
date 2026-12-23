# meta-shell 设计概要

## 目标

- 一个 Wayland 前端进程，同时承载 OSD、中心岛 bar、顶部进度条等 layer-shell surface。
- 后端只产出语义数据，不关心 UI 布局、尺寸、颜色、字体。
- 静态 UI 结构由可编译模板描述，运行期只做数据绑定、布局和绘制。
- 前端解释器保持通用：不包含具体组件名称、尺寸表或视觉常量。
- Wayland surface 也尽量由模板元数据声明，而不是在 Rust 里写死。

## 三层职责

```text
静态层
  examples/ui-source.json
    └─ meta-ui-compile -> ui-template.json
  theme.json（颜色、命名样式、九宫格 skin）
  负责：布局、视觉、状态样式、action、surface 宿主策略

动态层
  data-system.json
  data-workspaces.json
  data-tray.json
  data-media.json
  state.json / icons.json
  负责：数值、布尔状态、文本、列表、路径、ID、状态、palette、levels

前端层
  meta-gfx  Canvas、文字、颜色、图片绘制原语
  meta-ui   模板编译器、表达式 helper、布局、渲染
  meta-shell Wayland 宿主、配置/状态、inotify、热更新、action 分发
```

## 模板系统

### 编译

`ui-source.json` 只编译一次：

- `components` / `$ref`：编译期展开，检测循环引用。
- 每个 surface 的 `root` 展开后提取 `$bind` 依赖，生成 `dependencies`。
- 保留 `surface` 元数据，供宿主创建 layer surface。
- 输出 `ui-template.json`，前端同时内置一份 fallback。

### 运行期绑定

`meta-ui` 的模板运算符保持通用，不包含业务组件语义：

| 运算符 | 作用 |
| --- | --- |
| `$bind` | 从数据或局部作用域取值 |
| `$repeat` | 遍历数组，可带静态 `limit` 和局部别名 |
| `$if` | 条件渲染节点，或作为表达式选择 `then` / `else` |
| `$not` / `$nonempty` | 布尔反相 / 非空判断 |
| `$eq` | 值相等判断，用于静态状态分支 |
| `$bits` | 把布尔列表打包成 Dots 使用的位掩码 |
| `$first_upper` | 取首字母大写，用于 tray 文字回退 |
| `$format` | 静态前后缀、精度、不可用回退 |
| `$overflow_count` / `$overflow_text` | 列表截断后的 `+N` |
| `$gradient` | 用动态 palette 和静态角度/mix/opacity/base 生成渐变 |

节点原语：

```text
容器：Row / Column / Stack / Grid / Panel
内容：Text / Image / Rectangle / Bar / Dots / Clock / Levels / Spacer
```

`Bar` 支持静态 `min` / `max` 与动态原始数值，进度归一化由前端完成。

## Surface 宿主模型

模板中的普通 surface 可以只写节点树（例如 `osd`、`bar.center`），由宿主已有逻辑管理显隐和交互。

额外常驻 surface 通过 `surface` 元数据声明：

```json
"top-bars": {
  "surface": {
    "namespace": "meta-shell-top-bars",
    "layer": "overlay",
    "anchor": ["top"],
    "margin": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
    "exclusive_zone": 0,
    "input": "none"
  },
  "root": {
    "type": "Row",
    "children": []
  }
}
```

前端主进程扫描模板里所有带 `surface` 声明的条目，通用管理：

- 创建和销毁 `zwlr_layer_surface_v1`
- anchor / margin / layer / exclusive zone / 空或全量 input region
- 自然尺寸变化时重建 surface，同尺寸数据更新只换 buffer
- Configure / Closed 事件和重建
- 模板、主题、任意数据文件变化时统一刷新

Rust 代码中不出现 `top-bars` 等具体 hosted surface 名称。

旧的独立 `meta-shell-top-bars` 渲染器已移到单独仓库并归档：
https://github.com/aoterman12365/meta-shell-top-bars

## 动态数据契约

动态文件不包含宽高、间距、圆角、字体、颜色、布局方向、action 或 surface 策略。

### `data-system.json`

```json
{
  "version": 1,
  "updated_ms": 0,
  "metrics": {
    "cpu": { "available": true, "value": 12.3 },
    "memory": { "available": true, "value": 31.0 },
    "battery": { "available": true, "value": 98.0 },
    "temperature": { "available": true, "value": 41.0 }
  },
  "network": { "available": true, "connected": true, "kind": "wifi" },
  "flags": { "microphone": false, "notifications": false, "volume": true }
}
```

### `data-workspaces.json`

```json
{
  "version": 1,
  "updated_ms": 0,
  "items": [
    {
      "id": 1,
      "index": 1,
      "name": "1",
      "label": "1",
      "active": true,
      "urgent": false,
      "windows": [
        {
          "id": "window-id",
          "app_id": "foot",
          "icon": "/run/user/1000/meta-shell/icons/icon-xxx.png",
          "minimized": false,
          "focused": true
        }
      ]
    }
  ],
  "bar": { "label": "1" }
}
```

窗口列表完整输出；最大图标数与 `+N` 由模板 `limit` 和 overflow helper 决定。

### `data-tray.json`

```json
{
  "version": 1,
  "updated_ms": 0,
  "items": [
    {
      "id": "Fcitx",
      "title": "输入法",
      "status": "Active",
      "icon": "/run/user/1000/meta-shell/tray/icon-xxx.png"
    }
  ]
}
```

### `data-media.json`

```json
{
  "version": 1,
  "updated_ms": 0,
  "has_media": true,
  "title": "...",
  "artist": "...",
  "album": "",
  "status": "playing",
  "art_path": "/path/cover",
  "has_cover": true,
  "palette": ["#fefc47", "#070702"],
  "progress": 0.42,
  "visualizer": [0.08, 0.08]
}
```

`palette` 是从封面提取的内容派生数据；渐变视觉参数全部在模板中静态定义。

## 后端服务

```text
meta-shell-workspaces
  ├─ meta-shell-workspaces-niri
  ├─ meta-shell-workspaces-sway
  ├─ meta-shell-workspaces-hyprland
  ├─ meta-shell-workspaces-mango
  └─ meta-shell-workspaces-cosmic
meta-shell-system
meta-shell-tray
meta-shell-media
```

- 每个 WM 一个轻量 provider 二进制，由启动器按环境自动 `exec`。
- 共享 evdev、图标缓存、状态写入与数据构建逻辑在 `meta-shell-workspaces-core`。
- `meta-shell-system` 同时提供系统指标、网络语义和 flags。
- `meta-shell-tray` 只输出 tray item 列表和图标路径。
- `meta-shell-media` 只输出媒体语义、状态、palette 和 visualizer 数值。

## 媒体可视化（cava）

- `meta-shell-media` 仅在媒体播放且配置开启时启动 cava，暂停/停止时关闭
- cava 原始帧在服务内归一化并做快起慢落平滑，写入 `data-media.json.visualizer[]`
- 前端模板用 `Levels` 节点静态定义柱数、尺寸、颜色和间距
- 数据更新按模板 `dependencies` 只刷新引用 `media` 的 surface，避免 cava 帧触发中心岛和顶部条重绘

## 热更新与交互

- `ui-template.json`、`theme.json`、`config.json`：前端定时检查并重载。
- `data-*.json`、`state.json`：runtime 目录 inotify 监听。
- action 和 socket 目标写在静态模板中；workspace/window 的 ID 等动态字段通过 `$bind` 填入 payload。
- 中心岛 click hotspot 和 OSD 显隐仍由前端宿主负责，这是交互行为而不是组件视觉。

## 暂缓与后续

- 过渡动画、hover 高亮、中心 alert 文本展开动画。
- 现有 `config.json` 中旧 widget 视觉字段只保留兼容，不再驱动后端数据。
- 将更多宿主交互策略（显隐条件、热区等）逐步配置化前，应先保持显隐/点击行为稳定。

# Ripple Lab（快速迭代 UI 的 glslViewer 实验场）

这个目录是**开发用视觉实验工具**，不会被打包进 `cosmic-meta-osd` 运行时，也不会影响当前正在运行的 bar/OSD。

它提供一个本地 WebGL 页面（由系统自带的 Python 静态服务器 + Brave 打开），页面右上角有“使用文档”和 glslViewer 文档链接；同时保留 `ripple.frag` 作为 glslViewer / Shadertoy 兼容参考。实时预览：

- 俯视二维圆形水波
- 波高 → 可见光波长的连续映射（CPU 默认蓝 → 紫霓虹）
- 波长、频率、衰减、初始波长
- 灵动岛背景透明度、边缘羽化、软阴影
- 波纹靠近边缘时的透明度衰减
- 波源相对内容中心锚点的偏移

## 怎么用

在仓库根目录运行：

```bash
./tools/ripple-lab/run.sh
```

第一次启动会自动用 `grim` 截取当前屏幕（避开真实 bar 的区域），生成 `tools/ripple-lab/background.png` 作为透明叠加的背景参考，然后在 Brave 中打开本地 Ripple Lab 页面（默认 `http://127.0.0.1:8765/index.html`）。

> 也可以直接打开 `http://127.0.0.1:8765/index.html`；如果预览里想换背景，重新运行 `./tools/ripple-lab/run.sh 图片.png` 或在页面里点“更换背景图”。

也可以指定任意背景图（比如某个窗口截图）：

```bash
./tools/ripple-lab/run.sh ~/Pictures/window.png
```

预览页面里：

- **拖动滑块**：波纹初始波长/频率/衰减、停止淡出 `stop_fade_ms`、光谱范围（CPU 默认蓝 470nm → 紫 405nm）、霓虹混合、波源相对内容中心偏移、边缘羽化、顶部刘海/表面张力黏附（`meniscus_height` / `meniscus_strength`）、阴影、透明度和文字颜色等全部即时生效
- **拖动波源**：在画面上按住鼠标拖动，直接移动波源，观察相对内容中心锚点的偏移
- **立即触发 / 暂停继续 / 复制参数 JSON**：方便截帧对比和把最终参数搬到 Rust 配置
- **关闭预览**：直接关闭浏览器标签页；不要关闭正在运行的 `cosmic-meta-osd.service`，真实 bar 会保持运行
- **换背景**：用不同的截图重新运行脚本，观察在浅色/深色/复杂窗口上的透明和边缘效果
- **glslViewer 参考**：`ripple.frag` 保留同样公式，可用 [glslViewer](https://github.com/patriciogonzalezvivo/glslViewer/wiki) 打开；glslViewer 官方 wiki 也有命令行与 OSC 控制说明

## 主要调参位置（`ripple.frag` 顶部）

| 参数组 | 参数 | 作用 |
| --- | --- | --- |
| 几何 | `BAR_TOP`, `BAR_HEIGHT`, `*_WIDTH`, `*_OVERFLOW` | 模拟 bar 的锚点、偏移和宽度，用来观察出屏/边界效果 |
| 边缘 | `EDGE_FEATHER`, `EDGE_MIN_ALPHA`, `BG_ALPHA`, `SHADOW_ALPHA`, `SHADOW_SOFTNESS` | 背景越靠边缘越透明、阴影渐隐的无感效果 |
| 波源 | `CPU_ANCHOR`, `SOURCE_OFFSET`, `PULSE_PERIOD`, `PULSE_DURATION` | 波源相对内容中心的偏移和自动脉冲间隔 |
| 波参数 | `INITIAL_WAVELENGTH`, `FREQUENCY`, `FRONT_SPEED`, `DECAY_TIME`, `SPACE_DECAY` | 初始空间波长、时间频率、扩散速度、时间/空间衰减 |
| 光谱 | `SPECTRAL_FROM_NM`, `SPECTRAL_TO_NM` | 波高连续映射的波长端点；`470 → 405` 即蓝到紫，支持反向 |
| 霓虹 | `WHITE_MIX`, `BRIGHTNESS`, `RIPPLE_OPACITY` | 降低白混色、提高亮度得到蓝紫霓虹感 |
| 边缘波纹 | `RIPPLE_EDGE_FADE` | 波纹在灵动岛边缘是否随边缘遮罩更透明 |

## 当前默认值对应的设计方向

- CPU：初始空间波长更长（58px）
- 光谱：470nm 蓝 → 405nm 紫，连续变化
- 霓虹：`WHITE_MIX=0.02`，`BRIGHTNESS=1.25`
- 边缘：`EDGE_FEATHER=12`，边缘背景 alpha 降到中心值的 15%，阴影向外平滑衰减
- 波纹：在边缘按同一个 mask 更透明

## 注意

glslViewer 是 GPU/GLSL 预览，最终 Rust 端是 CPU/tiny-skia 近似实现；这里用于确定**视觉参数、公式结构、颜色和边缘手感**，定稿后再一次性移植到 `bar-ripple` / `osd-bar`，避免反复编译调试。

退出 lab 不会影响 `cosmic-meta-osd.service` 和 `cosmic-meta-osd-daemon.service`。

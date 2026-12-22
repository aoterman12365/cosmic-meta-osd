# cosmic-meta-osd

**Hold Meta and see your system stats, workspaces and now-playing media at a glance.**

[中文](README.zh-CN.md) | English

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![Wayland](https://img.shields.io/badge/Wayland-layer--shell-2ea44f)
![Nix Flake](https://img.shields.io/badge/Nix-flake-5277C3?logo=nixos&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-blue)

<p align="center">
  <img src="docs/screenshot.png" alt="cosmic-meta-osd screenshot" width="880" />
</p>

> Pure Rust, no GTK or web runtime, native Wayland layer-shell + wl_shm rendering; near-zero CPU while hidden, with hot-reloadable visuals.

A lightweight Rust Wayland frontend that shows a system widget, workspace pills and a media capsule while Meta is held, for compositors supporting `wlr-layer-shell`.

It only reads the runtime files published by the backend [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon) and draws with a native Wayland client, `wl_shm`, `tiny-skia` and `cosmic-text`. No GTK, libcosmic, iced, egui, Cairo, Pango or Python.

## 🧩 Architecture

```text
cosmic-meta-osd-daemon (backend)
  ├── built-in Rust providers (COSMIC / niri / sway / scroll / Hyprland / mango)
  ├── evdev Meta monitoring, desktop-entry/icon resolution and PNG icon cache
  └── atomic writes:
        $XDG_RUNTIME_DIR/cosmic-meta-osd/state.json   # workspaces (including scratchpad) + meta_held + fullscreen
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png
        $XDG_RUNTIME_DIR/cosmic-meta-osd/system.json  # battery / temperature / CPU / memory / network / volume

cosmic-meta-osd (this repository, Rust workspace)
  ├── crates/osd-core             config, state parsing, canvas/text/gradient, widget trait/registry
  ├── crates/widget-system        left rounded-square system metrics widget (progress bars + centered values)
  ├── crates/workspace-empty      clickable empty-workspace placeholder component (for persistent empty workspaces in sway/Hyprland)
  ├── crates/widget-workspaces    workspace pills and app icons
  ├── crates/widget-separator     vertical separator
  ├── crates/widget-media         media capsule: MPRIS, cover clock, cava visualizer
  ├── crates/widget-clock         floating bar clock widget
  ├── crates/widget-network       floating bar network status/rate widget
  ├── crates/widget-volume        floating bar volume widget
  ├── crates/widget-metrics       bar battery/temperature/cpu/memory widgets
  ├── crates/bar-ripple           translucent gradient ripple field: spatio-temporal decay and color addition
  ├── crates/osd-bar              three-island floating bar layout, rendering and ripple triggers
  └── crates/cosmic-meta-osd      binary: Wayland layer-shell, inotify, main loop
```

- Media metadata is queried directly from MPRIS D-Bus (`org.mpris.MediaPlayer2.Player`) by the frontend; it is never copied into the backend `state.json`.
- The frontend does not scan `.desktop` files or open input devices; workspace and icon state (including the scratchpad workspace) come from the backend files. Scratchpad windows are emitted by the backend as a regular workspace entry with a distinct name, so the frontend renders them with the exact same workspace pill code.
- Widgets are Rust workspace crates registered through a `Widget` trait + `WidgetRegistry`; the `layout` array controls their order.
- cava is started only when the OSD is visible, media is playing and visualizer is enabled; it is stopped immediately on hide or pause.
- The floating bar and OSD share one process, Wayland connection, font/text caches and state watcher; disabled bar widgets are never instantiated and disabling the bar creates no bar surfaces.

## ✨ Highlights

- 🖥 **Native Wayland**: `wlr-layer-shell` positioning (top/bottom, center/left/right and corners) with 2x buffer rendering
- 🪟 **Workspace pills**: small workspace number + thin divider on top, larger deduplicated app icons below (active highlighting, urgent border, minimized dimming, `+N` overflow); pill height automatically matches the media capsule
- 📊 **System widget** (far-left rounded square): equally spaced horizontal progress bars for battery, temperature, CPU and memory, with centered `prefix + value + suffix`; visible metrics, order, prefix/suffix, range and decimals are all configurable
- 🗂 **Scratchpad**: the backend emits scratchpad windows as a normal workspace entry with a different name (default `scratch`, configurable in backend `backend.json`); the same workspace pill code renders it with no special frontend path
- 🎵 **Media capsule** on the right side of the OSD:
  - Rounded-rectangle album cover merged with a clock face: tick marks and hour/minute/second hands over the cover; falls back to a rounded-rectangle clock face when no cover or no media (radius configurable via `cover_radius`)
  - Media capsule background gradient derived from album cover dominant colors (`cover_gradient`: toggle, angle, mix, opacity; falls back to solid color without cover)
  - Title, artists, album, progress bar and play/pause/stop status icon
  - Configurable cava audio visualizer bars read non-blockingly from a raw ASCII cava subprocess
  - No-media behavior is configurable: compact clock capsule, placeholder texts or hidden
  - Every display element can be toggled independently; fonts, sizes and colors for text, progress, clock and visualizer are configurable
  - Cover art supports MPRIS `file://` paths; remote `http(s)://` art falls back to the clock face
- 🪟 **Floating top bar**: three independent `overlay` layer-shell islands (left/center/right) plus a transparent center click hotspot; the clickable dot is the absolute anchor (`anchor_x`/`anchor_y`) and moving it moves the whole bar, while left/right islands use offsets relative to the screen edges; no window space is reserved and content, background opacity and shadow are configurable
- 🌊 **Ripple cues**: temperature/CPU/memory/battery/network/volume changes emit a top-down 2D water-surface ripple from the widget, spreading and decaying in time and space while wavelengths stretch; wave height maps continuously to visible-light wavelength for a flowing iridescent gradient, with phase-shifted overlapping ripples clipped to the floating islands only
- 🧩 **Plugin layout**: Rust workspace crates + `Widget` trait/registry, configured via `layout` + `widgets.<name>`; OSD built-ins: `system`, `separator`, `workspaces`, `media`; bar built-ins: `clock`, `network`, `volume`, `battery`, `temperature`, `cpu`, `memory`
- ⚡ **Hot reload**: `config.json` reloads within about a second; inotify hot reloads `state.json` / `icons.json` / `system.json`
- 🛡 **Stale protection**: OSD automatically hides if backend `updated_ms` is older than 3 seconds
- Old `config.json` fields keep working; a default layout is used when `layout` is omitted

## 📦 Dependencies

- A Wayland compositor supporting `zwlr_layer_shell_v1` and `wl_shm` (COSMIC, niri, sway, scroll, Hyprland, ...)
- Running [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon)
- Optional `cava` (1.0+, for audio visualization; if not found on `PATH`, visualization is disabled and everything else keeps working)
- Nix with flakes for the packaged build (or plain `cargo build`)

## 🚀 Quick Start (Nix Flake)

```bash
# build
nix build github:aoterman12365/cosmic-meta-osd

# run directly from the flake
nix run github:aoterman12365/cosmic-meta-osd

# or use it as a flake input
inputs.cosmic-meta-osd.url = "github:aoterman12365/cosmic-meta-osd";
# inputs.cosmic-meta-osd.packages.${pkgs.system}.default
```

Development:

```bash
nix develop
cargo build
cargo test
# render current runtime state/config to PNG without Wayland
cargo run -- --preview /tmp/osd.png
```

## ⚙️ Configuration

Config path: `~/.config/cosmic-meta-osd/config.json`  
Override with `COSMIC_META_OSD_CONFIG=/path/to/config.json`. See [`examples/config.json`](examples/config.json); missing fields use defaults.

### Basic / legacy-compatible fields

| Field | Default | Description |
| --- | --- | --- |
| `position` | `top-center` | `top-center`, `top-left`, `top-right`, `bottom-center`, `bottom-left`, `bottom-right` |
| `margin_top` / `margin_bottom` / `margin_left` / `margin_right` | `48` / `48` / `24` / `24` | layer-shell margins (logical pixels) |
| `ui_scale` | `1.0` | Scales widgets, fonts, paddings, radii and icons |
| `icon_size` | `22` | Icon logical size |
| `max_icons` | `5` | Max icons per workspace (1–16); overflow shows `+N` |
| `font_family` | `Sans` | Font family (fontconfig / cosmic-text fallback, CJK supported) |
| `number_font_size` | `15` | Workspace number/placeholder font size (logical px) |
| `more_font_size` | `11` | `+N` font size |
| `padding_x` / `padding_y` | `10` / `8` | Outer OSD padding |
| `pill_padding_x` / `pill_padding_y` | `10` / `5` | Workspace pill padding |
| `pill_gap` / `item_gap` | `6` / `5` | Widget gap / inner item gap |
| `osd_radius` / `pill_radius` | `18` / `13` | Outer / pill corner radius |
| `border_width` | `1` | Border width |
| `minimized_opacity` | `0.45` | Opacity for icons whose windows are all minimized |
| `meta_hide_delay_ms` | `150` | Delay before hiding after Meta is released (ms, 0–2000) to avoid flicker on quick taps |
| `colors.*` | see example | Colors accept `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `transparent` |

### Widget layout

```json
"layout": ["system", "separator", "workspaces", "separator", "media"]
```

- Each entry instantiates one widget in order. `name:instance` entries are supported (e.g. `"separator:2"`); config is read from `widgets["separator:2"]` with fallback to `widgets.separator`.
- `separator` is special: if there is no visible non-separator widget before or after it (for example `media` hidden in `hide` mode), it collapses automatically so no orphan line remains.
- Default layout: `["system", "separator", "workspaces", "separator", "media"]`.

### `hot_edge`

| Field | Default | Description |
| --- | --- | --- |
| `enabled` | `false` | Enable hot-edge dock reveal (`true` in the example and current config) |
| `edge` | `top` | Trigger edge: `top`, `bottom`, `left`, `right` |
| `size` | `2` | Hot-edge thickness (logical px) |
| `length` | `320` | Length of the centered trigger segment (logical px) |
| `hide_delay_ms` | `600` | Delay before hiding after the pointer leaves (ms) |

While shown, the OSD's input region covers the panel for hover highlighting and workspace clicks; while hidden it never intercepts input. Clicks are sent over `$XDG_RUNTIME_DIR/cosmic-meta-osd/control.sock` to the daemon, whose provider translates them into the appropriate compositor command.

### `osd_anchor`

The OSD and bar can use separate absolute anchors, or the OSD anchor can be positioned relative to the bar anchor (the clickable dot). The OSD anchor is its **top-center** point. Omitting `osd_anchor` preserves the legacy `position` + `margin_*` behavior.

```json
"osd_anchor": { "mode": "absolute", "x": "center", "y": 48 }
```

```json
"osd_anchor": { "mode": "bar", "dx": 0, "dy": 38 }
```

- `mode: "absolute"`: `x` is `"center"`, `"left"`, `"right"` or a logical pixel number; `y` is the top-center distance from the top edge.
- `mode: "bar"` (also accepts `"relative"` / `"relative_to_bar"`): `dx`/`dy` offset the OSD top-center from the bar's clickable dot anchor; moving the bar anchor moves the OSD with it.

### `bar`

The floating top bar shares the config file and process with the OSD. When enabled it creates three independent floating islands (left/center/right) plus a transparent hotspot fixed at the horizontal screen center (clicking it shows the OSD, leaving it starts the delayed hide; the visual islands never take pointer input).

| Field | Default | Description |
| --- | --- | --- |
| `enabled` | `false` | Enable the floating bar (enabled in the example config) |
| `hide_on_fullscreen` | `false` | Hide while a fullscreen window is active; visible by default, opt-in here |
| `anchor_x` | `"center"` | Absolute horizontal position of the clickable dot (and center island center): `"center"`, `"left"`, `"right"` or a logical pixel number; the only absolute horizontal anchor of the bar |
| `anchor_y` | `12` | Absolute logical y of the clickable dot center from the top edge; may be negative; every island and its text moves vertically around it without changing its rounded shape |
| `left_offset` / `right_offset` | `0` / `0` | Offsets of the left/right islands relative to the screen edges (may be negative); they share `anchor_y` as their vertical anchor |
| `padding_x` / `padding_y` | `8` / `4` | Inner padding of each island |
| `gap` | `10` | Gap between widgets inside one island |
| `radius` | `14` | Island corner radius |
| `border_width` | `0` | Border width; no border by default |
| `opacity` | `1.0` | Global opacity multiplier |
| `background` / `border` | `rgba(18, 19, 24, 0.55)` / `rgba(255, 255, 255, 0.10)` | Island background/border colors |
| `text_color` | `rgba(255,255,255,0.92)` | Default bar text color; per-widget `widgets.<name>.text_color` overrides it |
| `edge_feather` / `edge_min_alpha` | `10` / `0.15` | Island edge feather width (logical px) and minimum edge background alpha ratio |
| `meniscus_enabled` / `meniscus_height` / `meniscus_strength` | `true` / `14` / `7` | Top-notch / surface-tension attachment: when an island crosses the top screen edge, only its edge/shadow contour flares symmetrically like a meniscus; no content reflow and no gravity sag |
| `shadow` / `shadow_pad` / `shadow_opacity` | `true` / `10` / `0.24` | Soft shadow toggle, transparent padding and opacity |
| `click_radius` / `dot_opacity` | `11` / `0.12` | Center hotspot radius and subtle dot opacity (0 hides it) |
| `font_size` | `12` | Default bar widget font size |
| `left` / `center` / `right` | `["cpu","memory","temperature"]` / `["clock"]` / `["volume","network","battery"]` | Widget lists for each slot; move widgets freely or leave slots empty; the center hotspot always stays available |
| `ripple.*` | see below | Global ripple parameters (per-widget overrides under `widgets.<name>.ripple`) |

`bar.ripple`:

| Field | Default | Description |
| --- | --- | --- |
| `enabled` | `true` | Enable ripple effects |
| `max_height` | `15` | Ripple height/intensity scale (default 15, higher is more visible, range 0–64) |
| `speed` | `230` | Wavefront speed in logical pixels/second |
| `initial_wavelength` | `34` | Initial wavelength |
| `wavelength_time_growth` | `0.70` | Wavelength stretch factor per second |
| `wavelength_space_growth` | `0.008` | Wavelength stretch factor per logical pixel of distance |
| `decay_ms` | `1500` | Temporal amplitude decay constant in milliseconds |
| `space_decay` | `650` | Spatial amplitude decay distance in logical pixels |
| `duration_ms` | `4500` | Maximum lifetime of one ripple |
| `stop_fade_ms` | `1200` | Smooth damping fade-out duration before ending (ms, 20–15000) using smoothstep; avoids abrupt disappearance; overridable per-widget via `ripple.stop_fade_ms` |
| `opacity` | `0.55` | Overall ripple surface opacity |
| `fps` | `30` | Animation frame rate only while ripples are active; no timer runs when idle |
| `frequency` | `6.8` | Temporal wave frequency (Hz); phase flows as `k·r − 2π·f·t`, together with spatial wavelength determining outward motion |
| `wavelength_min_nm` / `wavelength_max_nm` | `410` / `690` | Visible-light wavelength range (nm, 380–780) that wave height maps to continuously |
| `cross_islands` | `true` | Whether a ripple may propagate across gaps to other islands; when false it stays inside its source island |

Bar widgets are configured under `widgets.<name>` in the same table as OSD widgets. Values are shown without name prefixes by default; customize `prefix` / `suffix` as needed:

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

- `clock`: `format` accepts `strftime`-style strings (`%H:%M`, `%S`, ...); refreshes per second when `%S` is present, otherwise per minute.
- `network`: draws an umbrella-shaped WiFi icon by default (`show_label=false`) instead of `WLAN` text; set `show_label=true` to restore text. Supports `wifi_label`, `ethernet_label`, `other_label`, `offline_label`, `unavailable_label`, `show_rate`, `rate_suffix`, `prefix`/`suffix`, `font_size`, `text_color`.
- `volume`: `prefix`/`suffix`, `muted_label`, `unavailable_label`, `font_size`, `text_color`.
- `battery` / `temperature` / `cpu` / `memory`: `prefix`/`suffix`, `min`/`max`, `decimals`, `font_size`, `text_color`.
- Each changing widget may define a `ripple` object to override its own ripple independently: `enabled`, `color_low`, `color_high`, `color`, `delta`, `high`, `low`, `cooldown_ms`, `rate_threshold`, `speed`, `wavelength`, `frequency`, `decay_ms`, `space_decay`, `duration_ms`, `stop_fade_ms`, `wavelength_min_nm` / `wavelength_max_nm` (or `spectrum_min_nm` / `spectrum_max_nm`), `wavelength_time_growth`, `wavelength_space_growth`, `cross_islands`, plus compatible `speed_scale` / `wavelength_scale` / `decay_scale`. Default colors are network blue, volume purple, battery green, temperature orange, CPU cyan and memory violet; ripples are top-down 2D circular wave surfaces whose height maps continuously to spectral color, blended when overlapping.

Trigger a widget ripple manually for testing:

```bash
cosmic-meta-osd --trigger-ripple cpu
cosmic-meta-osd --trigger-ripple temperature --ripple-amplitude 1.2
```

The frontend also listens on `$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock` (mode `0600`):

```bash
printf 'cpu\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock
printf '{"widget":"cpu","amplitude":1.0}\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock
```

Accepted names: `cpu`, `memory`/`mem`, `temperature`/`temp`, `battery`/`bat`, `network`/`net`, `volume`/`vol`; the widget's configured colors and ripple parameters are used.

### `widgets.system`

Placed on the far left of the layout, rendered as a rounded square. Rows are laid out evenly from top to bottom in the order of `items`; each row is a horizontal progress bar with centered value text overlaid.

| Field | Default | Description |
| --- | --- | --- |
| `size` | `68` | Square side length (logical px, scaled by `ui_scale`) |
| `padding` | `5` | Inner padding of the square |
| `row_gap` | `2.5` | Gap between rows |
| `row_radius` | `3` | Row progress-bar corner radius |
| `font_size` | `10` | Value text font size |
| `radius` | follows `pill_radius` | Square corner radius |
| `background` / `track_color` / `fill_color` / `text_color` | follows theme | Optional color overrides; defaults: `colors.pill` background, white 10% track, 62% `colors.pill_active` fill, `colors.text` text |
| `items` | battery/temperature/CPU/memory | Ordered array; array order is top-to-bottom order; remove or empty the array to hide the widget |

Per-item fields:

| Field | Default | Description |
| --- | --- | --- |
| `metric` | required | `battery`, `temperature`, `cpu`, `memory` |
| `prefix` | `B` / `T` / `C` / `M` | Characters shown before the value; may be empty |
| `suffix` | `%` / `°C` / `%` / `%` | Unit shown after the value; may be empty |
| `min` / `max` | `0`–`100`; temperature `20`–`100` | Progress-bar mapping range |
| `decimals` | `0` | Decimal places (0–3) |

Data comes from backend `system.json`; if it is older than 5 seconds or the metric is unavailable, the row shows `--` with an empty bar.

### `widgets.workspaces`

| Field | Default | Description |
| --- | --- | --- |
| `icon_scale` | `1.6` | Workspace app icon size multiplier relative to root `icon_size` |
| `number_gap` | `2` | Vertical gap between the workspace number and icon row (logical px) |
| `divider_offset` | `0` | Vertical divider offset (logical px, negative moves up; current config uses `-6.4` to align with the bottom of the battery row) |
| `number_offset` | `0` | Extra vertical offset for the workspace number (logical px, negative moves up; current config uses `-3.5`) |
| `label_mode` | `name` | Top label content: `index`, `name`, or `both` (collapses to one value when name equals the index) |
| `label_separator` | `" "` | Separator between index and name in `both` mode |
| `empty_workspace.enabled` | `true` | Show the clickable empty-window placeholder in empty workspaces; disable to hide it |
| `empty_workspace.bg_color` / `border_color` | unset | Optional background/border colors for the vertical-capsule empty-window placeholder |
| `focus_bg_color` | `rgba(161, 192, 235, 0.24)` | Focused window icon highlight background (defaults to the COSMIC theme blue `#A1C0EB`); supports all color formats |
| `focus_border_color` | `#a1c0eb` | Focused window icon highlight border color |
| `show_divider` | `true` | Draw a thin horizontal divider between the number and icon row |
| `divider_width` | `0.5` | Divider thickness (logical px) |
| `divider_alpha` | `0.24` | Divider opacity |
| `divider_color` | unset | Optional divider color override (defaults to the current pill text color + `divider_alpha`) |

Workspace pills use a vertical layout: the number hugs the top while the larger icon row takes the remaining vertical space; pills stretch to match the media capsule height when present. Set backend `backend.json` `icon_px` to `96` or higher to keep the enlarged icons crisp.

### `widgets.separator`

| Field | Default | Description |
| --- | --- | --- |
| `spacing` | `9` | Total logical width occupied by the separator |
| `line_width` | `1` | Line thickness |
| `height_fraction` | `0.56` | Line height as a fraction of content height |
| `alpha` | `0.55` | Opacity multiplier |
| `color` | unset | Optional color override; defaults to `colors.border` lifted to a visible alpha |

### `widgets.media`

| Field | Default | Description |
| --- | --- | --- |
| `width` | `270` | Total capsule width (logical px, including padding) |
| `padding_x` / `padding_y` | `10` / `8` | Capsule padding |
| `gap` | `10` | Gap between cover, text column and visualizer column |
| `clock_size` | `48` | Cover clock area size (logical px, rounded square) |
| `cover_radius` | `10` | Cover/clock face corner radius (logical px) |
| `row_gap` | `4` | Gap between text/progress rows |
| `show_clock` | `true` | Draw clock ticks and hands on the circular face |
| `show_cover` | `true` | Show album cover (if false, use a plain clock face) |
| `show_title` / `show_artist` / `show_album` | `true` / `true` / `false` | Toggle title / artist / album |
| `show_progress` | `true` | Toggle progress bar |
| `show_status` | `true` | Toggle play/pause/stop icon |
| `show_when_no_media` | `true` | Keep showing the capsule when no media; `false` hides it |
| `no_media_mode` | `clock` | `clock` (fallback circular clock; shrinks to a compact clock capsule when no placeholder text), `placeholder` (show placeholder text), `hide` |
| `placeholder_title` / `placeholder_artist` | `""` / `""` | Placeholder text for no-media modes |
| `title_font_size` / `artist_font_size` / `album_font_size` | `13.5` / `11.5` / `10.5` | Font sizes |
| `title_color` / `artist_color` / `album_color` | unset | Optional color overrides |
| `progress_height` | `3` | Progress bar height |
| `progress_color` | `colors.pill_active` | Progress bar fill |
| `clock.show_ticks` / `clock.show_hands` / `clock.show_second_hand` | `true` | Clock tick/hand/second-hand toggles |
| `clock.face_color` / `clock.hand_color` / `clock.second_color` / `clock.tick_color` / `clock.cover_overlay` | unset | Color overrides |
| `cover_gradient.enabled` | `true` | Derive a capsule background gradient from cover colors; falls back to solid color without cover |
| `cover_gradient.angle` | `135` | Gradient angle in degrees (0 = left to right) |
| `cover_gradient.mix` | `0.42` | Blend ratio toward the dark base background (0 keeps raw color, 1 fully blended) |
| `cover_gradient.opacity` | `0.92` | Gradient layer opacity |
| `visualizer.enabled` | `true` | Top-level `show_visualizer` is also accepted |
| `visualizer.bars` | `12` | Bar count (1–64, also passed to cava `bars`) |
| `visualizer.width` / `height` / `gap` | `48` / `36` / `2` | Visualizer column logical size and bar gap |
| `visualizer.color` | `colors.pill_active` | Bar color |
| `visualizer.show_when_paused` | `true` | Keep idle baseline visible when paused; `false` hides bars while paused |
| `visualizer.cava_path` | `cava` | cava executable |
| `visualizer.framerate` | `30` | cava framerate |
| `visualizer.sensitivity` | `100` | cava sensitivity percentage (cava syntax: 100 default, 200 doubles) |
| `visualizer.input_method` / `visualizer.input_source` | `pipewire` / `auto` | cava input method/source; switch to `pulse` / `auto` if PipeWire capture misbehaves |

If `show_title`, `show_artist`, `show_album`, `show_progress` and `show_status` are all disabled (and `show_album` remains false), the text column is removed and the capsule shrinks to the cover clock plus the visualizer column (if enabled).

cava's generated config lives at `$XDG_RUNTIME_DIR/cosmic-meta-osd/cava-<pid>.conf` and is removed on exit. The subprocess runs only while the OSD is visible, MPRIS status is Playing and `visualizer.enabled=true`; it is killed immediately on hide or pause.

## 📡 Runtime Protocol

Files read by the frontend:

- `$XDG_RUNTIME_DIR/cosmic-meta-osd/state.json`: `meta_held`, `fullscreen`, `updated_ms` (`CLOCK_MONOTONIC` ms), `workspaces[]` (scratchpad windows appear as a regular workspace entry added by the backend)
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json`: `icon_px`, `theme`, `icons{app_id: PNG absolute path}`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png`: pre-rendered icons
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/system.json`: `battery` / `temperature` / `cpu` / `memory` / `network` / `volume` metrics and `updated_ms`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/control.sock`: frontend → daemon Unix socket action channel (`focus_window`, `refresh`, `activate_workspace`, `set_interests`)
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/ripple.sock`: frontend manual ripple trigger socket (plain widget name or JSON `{"widget":"cpu","amplitude":1.0}`)

Override the runtime directory with `COSMIC_META_OSD_RUNTIME_DIR=/tmp/...`. State older than 3 seconds is treated as stale and hides the OSD.

### UI iteration lab

Tune ripples, spectral colors, edge feathering, shadow and source offsets live in the browser without touching the running bar:

```bash
./tools/ripple-lab/run.sh
```

See [`tools/ripple-lab/README.md`](tools/ripple-lab/README.md).

## 🔍 Debugging

```bash
# dump current state file
cosmic-meta-osd --print-state

# verbose logs
cosmic-meta-osd -v

# render the current config/state/icons to PNG without Wayland
cosmic-meta-osd --preview /tmp/osd.png
```

## 📄 License

MIT — see [LICENSE](LICENSE).

---

> 🤖 The code in this project was generated by AI.

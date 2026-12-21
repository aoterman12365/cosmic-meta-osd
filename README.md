# cosmic-meta-osd

[中文说明](README.zh-CN.md) | English

A lightweight "hold Meta" workspace icon OSD frontend for Wayland compositors that support `wlr-layer-shell`.

It renders a top-center (or configurable) overlay with workspace pills and application icons while Meta is held. It is completely decoupled from compositor state collection: the companion daemon [`cosmic-meta-osd-daemon`](https://github.com/aoterman12365/cosmic-meta-osd-daemon) watches the compositor and input devices and writes two read-only runtime files; this frontend only reads them and renders.

No GTK, no Python, no Rust runtime. Only Wayland client + Cairo/Pango + `json-c`.

## Architecture

```text
cosmic-meta-osd-daemon
  ├── provider plugins (COSMIC / niri / sway / scroll / Hyprland / mango)
  ├── evdev Meta press/release monitoring
  ├── .desktop + icon theme resolver
  └── writes:
        $XDG_RUNTIME_DIR/cosmic-meta-osd/state.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json
        $XDG_RUNTIME_DIR/cosmic-meta-osd/icons/icon-*.png
                    │  (inotify + atomic rename)
                    ▼
cosmic-meta-osd (this repository)
  └── reads files, draws layer-shell OSD with Cairo/Pango
```

The frontend never talks to the compositor's workspace protocols, never scans `.desktop` files, and never opens input devices. All data comes from the state files owned by `cosmic-meta-osd-daemon`.

## Features

- Top/bottom/left/right configurable placement via `wlr-layer-shell`
- Rounded workspace pills with workspace number and deduplicated app icons
- Active workspace highlight, urgent workspace border, minimized icon dimming
- Optional overflow count (`+N`) when a workspace has more icons than `max_icons`
- Hot reload of `config.json` via polling `stat()` (~1 s)
- Hot reload of state/icons via `inotify` on the runtime directory
- Automatic hide when the daemon stops updating `updated_ms` (stale state guard)
- Configurable colors (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `transparent`), sizes, spacing, fonts, opacity and position

## Requirements

- A Wayland compositor supporting `zwlr_layer_shell_v1` (`wlr-layer-shell-unstable-v1`) and `wl_shm` (COSMIC, niri, sway, scroll, Hyprland, etc.)
- A running `cosmic-meta-osd-daemon` from https://github.com/aoterman12365/cosmic-meta-osd-daemon
- Nix with flakes enabled for the packaged build (manual compilation is also possible)

## Usage with Nix flakes

```bash
# Build
nix build github:aoterman12365/cosmic-meta-osd

# Run from the flake
nix run github:aoterman12365/cosmic-meta-osd

# Or add as a flake input
inputs.cosmic-meta-osd.url = "github:aoterman12365/cosmic-meta-osd";
# then use inputs.cosmic-meta-osd.packages.${pkgs.system}.default
```

## Configuration

Config path: `~/.config/cosmic-meta-osd/config.json`  
Override: `COSMIC_META_OSD_CONFIG=/path/to/config.json`

An example is in [`examples/config.json`](examples/config.json). Missing keys keep their defaults.

| Key | Default | Description |
| --- | --- | --- |
| `position` | `top-center` | `top-center`, `top-left`, `top-right`, `bottom-center`, `bottom-left`, `bottom-right` |
| `margin_top` / `margin_bottom` / `margin_left` / `margin_right` | `48` / `48` / `24` / `24` | Layer-shell margins in logical pixels |
| `ui_scale` | `1.0` | Scales widget sizes, fonts, paddings, radii and icons |
| `icon_size` | `22` | Logical icon size |
| `max_icons` | `5` | Maximum icons shown per workspace (1–16), overflow shown as `+N` |
| `font_family` | `Sans` | Pango font family |
| `number_font_size` | `15` | Workspace number/fallback font size (px) |
| `more_font_size` | `11` | `+N` font size (px) |
| `padding_x` / `padding_y` | `10` / `8` | Outer OSD padding |
| `pill_padding_x` / `pill_padding_y` | `10` / `5` | Workspace pill padding |
| `pill_gap` / `item_gap` | `6` / `5` | Spacing between pills / items |
| `osd_radius` / `pill_radius` | `18` / `13` | Corner radii |
| `border_width` | `1` | Border width |
| `minimized_opacity` | `0.45` | Opacity of icons whose windows are all minimized |
| `colors.background` | `rgba(18, 19, 24, 0.88)` | OSD background |
| `colors.border` | `rgba(255, 255, 255, 0.10)` | OSD border |
| `colors.pill` | `rgba(255, 255, 255, 0.08)` | Inactive pill fill |
| `colors.pill_border` | `rgba(255, 255, 255, 0.04)` | Inactive pill border |
| `colors.pill_active` | `#a1c0eb` | Active pill fill |
| `colors.pill_active_border` | `rgba(255, 255, 255, 0.30)` | Active pill border |
| `colors.urgent` | `#e06c75` | Urgent pill border |
| `colors.text` | `rgba(255, 255, 255, 0.92)` | Inactive text |
| `colors.text_active` | `#12141a` | Active pill text |

> If you increase `icon_size` / `ui_scale` significantly, also increase `icon_px` in `~/.config/cosmic-meta-osd/backend.json` (daemon config) so the pre-rendered PNGs stay sharp.

## Runtime files (read-only contract)

The frontend reads:

- `$XDG_RUNTIME_DIR/cosmic-meta-osd/state.json`
- `$XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json`
- PNGs referenced by `icons.json`

Override runtime dir for testing: `COSMIC_META_OSD_RUNTIME_DIR=/tmp/...`

`state.json` fields used by the frontend:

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

`icons.json` maps `app_id` to a pre-rendered PNG path:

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

## systemd user service

An example unit is in [`examples/cosmic-meta-osd.service`](examples/cosmic-meta-osd.service). Both this frontend and the daemon are normally started on `graphical-session.target` with `ConditionEnvironment=WAYLAND_DISPLAY`.

## Debugging

```bash
cosmic-meta-osd -v
cosmic-meta-osd --print-state
```

## License

MIT — see [LICENSE](LICENSE).

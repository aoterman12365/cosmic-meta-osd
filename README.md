# meta-shell

**Hold Meta and see your system stats, workspaces and now-playing media at a glance.**

[中文](README.zh-CN.md) | English

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![Wayland](https://img.shields.io/badge/Wayland-layer--shell-2ea44f)
![Nix Flake](https://img.shields.io/badge/Nix-flake-5277C3?logo=nixos&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-blue)

<p align="center">
  <img src="docs/screenshot.png" alt="meta-shell screenshot" width="880" />
</p>

A lightweight Rust Wayland frontend for compositors supporting `wlr-layer-shell`. One frontend process hosts the hold-Meta OSD, the floating center island bar and the top-edge metric bars.

The backend services in [`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon) publish **semantic data only**. All visual structure, geometry, typography, colors and state styling live in a static template and theme. The frontend compiles/loads the template once, binds runtime data and renders through [`meta-ui`](crates/meta-ui).

## 🧩 Architecture

```text
meta-shell-daemon (semantic data only)
  ├── meta-shell-workspaces  per-WM provider binaries + evdev Meta -> state.json, icons.json, data-workspaces.json
  ├── meta-shell-system      metrics + network + flags -> data-system.json
  ├── meta-shell-tray        StatusNotifierItem items -> data-tray.json, tray/
  └── meta-shell-media       MPRIS metadata/state/palette -> data-media.json

meta-shell (this repository)
  ├── crates/meta-gfx             canvas, text, color and image primitives
  ├── crates/meta-ui              static-template compiler + declarative UI runtime
  └── crates/meta-shell           binary: Wayland layer-shell host, config/state, inotify, template interpreter
```

The old standalone top-bars renderer has been removed from this workspace and archived separately: https://github.com/aoterman12365/meta-shell-top-bars

## 🧱 Static UI and semantic data

The boundary is strict:

- **Static (compiled/theme files)**: layout, sizes, padding, gaps, fonts, colors, gradients, radii, state styles, actions, surface metadata, metric min/max/prefix/suffix formatting.
- **Dynamic (runtime files)**: values, booleans, text, lists, icon/cover paths, workspace/window IDs, status, palette extracted from cover art and visualizer levels.
- **Frontend**: generic template compiler/interpreter, generic hosted-surface lifecycle and Wayland rendering. No widget-specific Rust code names are required for hosted surfaces.

### Template pipeline

```text
examples/ui-source.json
  └─ meta-ui-compile
      └─ examples/ui-template.json (also embedded fallback)
```

`ui-source.json` supports:

- Components and compile-time `$ref` expansion with cycle detection
- `$bind` data lookup with scoped locals
- `$repeat` with static `limit`, `$if` / `$if {then, else}`
- Generic helpers: `$not`, `$nonempty`, `$eq`, `$bits`, `$first_upper`, `$format`, `$overflow_count`, `$overflow_text`, `$gradient`
- Automatic per-surface data dependency extraction
- Surface declarations with host metadata: `surface.namespace`, `layer`, `anchor`, `margin`, `exclusive_zone`, `input`
- Node kinds: `Row`, `Column`, `Stack`, `Grid`, `Panel`, `Text`, `Image`, `Rectangle`, `Bar`, `Dots`, `Clock`, `Levels`, `Spacer`

Current surfaces in `examples/ui-source.json`:

```text
osd         hold-Meta overlay (system / workspaces / tray / media components)
bar.center  floating center island
top-bars    hosted top-edge metric bars (surface metadata + Row of Dots/Bar)
```

`top-bars` is declared entirely in the template. The frontend scans all hosted surfaces from template metadata and creates layer surfaces generically from `namespace/layer/anchor/margin/exclusive_zone/input`; adding another similar overlay surface should be a template/config change.

Compile and install a template:

```bash
cd ~/mynixos/nixos
# after editing examples/ui-source.json
cargo run -p meta-ui --bin meta-ui-compile -- \
  examples/ui-source.json examples/ui-template.json
cp examples/ui-template.json ~/.config/meta-shell/ui-template.json
```

The frontend watches `~/.config/meta-shell/ui-template.json` and hot-reloads it.

### Dynamic runtime files

Default runtime directory: `$XDG_RUNTIME_DIR/meta-shell`

- `state.json`: backend workspace/window snapshot + `meta_held` / `fullscreen`
- `icons.json` + `icons/icon-*.png`: cached application icons
- `data-system.json`: `metrics.{cpu,memory,battery,temperature}.{available,value}`, `network.{available,connected,kind}`, `flags.{microphone,notifications,volume}`
- `data-workspaces.json`: `items[{id,index,name,label,active,urgent,windows[{id,app_id,icon,minimized,focused}]}]`, `bar.label`
- `data-tray.json`: `items[{id,title,status,icon}]`
- `data-media.json`: `has_media`, `title`, `artist`, `album`, `status`, `art_path`, `has_cover`, `palette`, `progress`, `visualizer`
- `workspaces.sock`: frontend → workspace service (`activate_workspace`, `focus_window`, `refresh`)

Static config/theme files under `~/.config/meta-shell/`:

- `ui-template.json`: compiled UI template
- `theme.json`: colors, named styles and nine-slice skins
- `config.json`: legacy/host placement settings still used by the frontend (bar anchor, OSD placement, hot edge, interaction timing)

## ✨ Highlights

- **One frontend process** hosts OSD, center bar and top bars
- **Template-compiled UI**: nested components are expanded once; runtime only binds data
- **Generic hosted surfaces**: surface metadata is template-driven, not hardcoded per widget
- **Static state styling**: focused/urgent/minimized/attention/offline/playing states are selected in the template from semantic booleans
- **Content-derived palette only**: the media gradient takes raw cover-art colors from data, while angle/mix/opacity/base stay static
- **Hot reload**: template/theme/config changes are watched; `data-*.json` updates arrive via inotify
- **Cava visualizer**: backend `meta-shell-media` runs cava, smooths normalized levels and publishes `visualizer[]`; the template renders them with `Levels`
- **Dependency-aware redraw**: a `data-*` update only marks surfaces whose template `dependencies` reference that namespace
- **Deferred**: transition animations and hover highlight; FDE/Secure Boot work happens outside this repo

## 📦 Dependencies

- Wayland compositor supporting `zwlr_layer_shell_v1` and `wl_shm`
- Running backend services from [`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon): `meta-shell-workspaces`, `meta-shell-system`, `meta-shell-tray`, `meta-shell-media`
- Nix with flakes for the packaged build, or plain Cargo

## 🚀 Build and run

```bash
cd ~/mynixos/nixos

# evaluate only
nix flake check --no-build

# build home configuration without activating
home-manager build --flake .#hi --no-out-link

# activate
home-manager switch --flake .#hi
```

Direct Cargo checks/tests:

```bash
cargo check --workspace --all-targets
cargo test --workspace
```

## 📡 Runtime and debugging

```bash
# print state.json
meta-shell --print-state

# verbose logs
meta-shell -v

# render the current OSD data to PNG without Wayland
meta-shell --preview /tmp/osd.png
```

Override runtime/config paths with `META_SHELL_RUNTIME_DIR` / `META_SHELL_CONFIG`.

## 📚 Documentation

- [Design overview](docs/design.md) (design boundaries, template/surface model, data contract)
- [`meta-ui` runtime and template reference](crates/meta-ui/README.md)
- [`meta-shell-daemon`](https://github.com/aoterman12365/meta-shell-daemon)

## 📄 License

MIT — see [LICENSE](LICENSE).

# meta-ui

`meta-ui` is a small declarative UI runtime for Wayland overlay tools.
It turns a JSON component tree and a theme/skin description into pixels on an
`osd_core::Canvas`. It intentionally does not implement QML, CSS, a scripting
language, window management or text input.

## Current primitives

- Containers: `Row`, `Column`, `Stack`, `Panel`
- Content: `Text`, `Image`, `Bar`, `Dots`, `Rectangle`, `Spacer`
- Styles: colors/tokens, font, padding, spacing, align/justify, grow, opacity,
  radius, border, reserved text `slots`
- Center-anchor layout: a `Row` with `center_symmetric: true` centers the child
  marked `anchor_center` and makes the row symmetric around it
- Skins: nine-slice PNG/JPEG backgrounds with `slice`, `content_insets`,
  `outsets`, `scale`, and per-state image/opacity overrides
- Actions: a string `action` id per node, with `LayoutTree::hit_test`
- Layout is handled by simple intrinsic Row/Column/Stack sizing for now. A
  layout engine such as `taffy` can replace this layer without changing the
  UI spec or renderer.

`%` dimensions are not supported yet. Numeric dimensions are logical pixels;
string values such as `"12px"` and `"auto"` are also accepted.

## UI spec

```json
{
  "version": 1,
  "root": {
    "type": "Panel",
    "skin": "island.center",
    "children": [
      {
        "type": "Row",
        "spacing": 10,
        "align": "center",
        "children": [
          { "type": "Text", "text": "18:52", "style": "bar.clock" },
          { "type": "Dots", "rows": 3, "mask": 2, "color": "flags" }
        ]
      }
    ]
  }
}
```

Any node can have `id`, `style`, `action`, `visible`, `opacity`, and style
overrides. `Panel` defaults to `Stack` layout; set `"layout": "row"` or
`"layout": "column"` to change it. `Row`/`Column`/`Stack` have fixed layout
modes.

For the center island, mark the clock text with `anchor_center: true` and set
`center_symmetric: true` on the parent `Row`. A `Text` node with `slots: 5`
reserves at least the width of five `"0"` digits while keeping the text
centered in that slot.

## Theme and skins

```json
{
  "colors": { "text": "rgba(255, 255, 255, 0.62)" },
  "styles": {
    "bar.clock": {
      "color": "text",
      "font_size": 12,
      "font_weight": 600
    }
  },
  "skins": {
    "island.center": {
      "image": "skin.png",
      "scale": 2,
      "slice": { "left": 16, "right": 16, "top": 16, "bottom": 16 },
      "content_insets": { "left": 14, "right": 14, "top": 8, "bottom": 8 },
      "outsets": { "left": 4, "right": 4, "top": 4, "bottom": 4 }
    }
  }
}
```

- `scale`: image pixels per logical pixel (2 for 2x assets).
- `slice`: nine-slice corner sizes in logical pixels.
- `content_insets`: where children are placed inside the node's body rect.
- `outsets`: transparent/shadow area outside the body rect. The body rect is
  also the hit-test area; outsets never become clickable.

Relative assets resolve against the theme file directory plus optional
`asset_root`. A skin state can override the image and opacity:

```json
{
  "image": "pill.png",
  "slice": { "left": 12, "right": 12, "top": 12, "bottom": 12 },
  "states": {
    "active": { "image": "pill-active.png" },
    "hover": { "opacity": 0.85 }
  }
}
```

## Preview

```bash
cargo run -p meta-ui --example render -- \
  crates/meta-ui/examples/demo/spec.json \
  crates/meta-ui/examples/demo/theme.json \
  /tmp/meta-ui-preview.png
```

## Host responsibilities

`meta-ui` does not create Wayland surfaces. The host still owns:

- layer-shell surfaces, anchors, margins and output scale
- `wl_shm` buffers and commit/damage
- input regions and pointer events
- translating pointer hits from `LayoutTree::hit_test` into backend actions

This keeps the runtime reusable for bars, OSDs, popups, HUDs and other simple
overlay tools.

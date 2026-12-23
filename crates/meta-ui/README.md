# meta-ui

`meta-ui` is a small declarative UI runtime for Wayland overlay tools. It turns
a static JSON template plus runtime data and a theme into an `meta_gfx::Canvas`.
It intentionally does not implement QML, CSS, a scripting language, window
management or text input.

## Static template pipeline

`examples/ui-source.json` is compiled to `examples/ui-template.json` with:

```bash
cargo run -p meta-ui --bin meta-ui-compile -- source.json template.json
```

Compilation expands `$ref` components once (with cycle detection), extracts
per-surface `$bind` dependencies and preserves optional `surface` host metadata.
`Template::surface_spec(name, &DataStore)` instantiates a surface at runtime.

### Template operators

- `$bind`: look up a dotted data path or scoped local
- `$repeat`: `{ "source": ..., "as": "item", "limit": N }`; local alias in scope
- `$if`: conditionally render a node, or `$if`/`then`/`else` expression
- `$not`, `$nonempty`, `$eq`: generic boolean helpers
- `$bits`: pack an array of boolean values into a `u64` mask (for `Dots`)
- `$first_upper`: uppercase the first character of a string
- `$format`: `{ "value", "available", "prefix", "suffix", "decimals", "fallback" }`
- `$overflow_count`, `$overflow_text`: count/format items beyond a static limit
- `$gradient`: `{ "colors", "base", "mix", "angle", "opacity" }`; only the
  palette colors are dynamic, visual parameters are static

Data dependencies for each surface are computed by the compiler and stored in
the compiled template.

### Hosted surface metadata

A surface whose source is an object may declare how the host should place it:

```json
{
  "surfaces": {
    "extra": {
      "surface": {
        "namespace": "my-overlay",
        "layer": "overlay",
        "anchor": ["top"],
        "margin": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
        "exclusive_zone": 0,
        "input": "none"
      },
      "root": { "type": "Row", "children": [] }
    }
  }
}
```

The compiler preserves this metadata; `Template::hosted_surface_names()` lists
declared surfaces and `Template::surface_decl(name)` parses anchor, layer,
margins, exclusive zone and input mode for the host.

## Primitives

- Containers: `Row`, `Column`, `Stack`, `Grid`, `Panel`
- Content: `Text`, `Image`, `Rectangle`, `Bar`, `Dots`, `Clock`, `Levels`, `Spacer`
- `Bar`: `value` plus optional `min` / `max`; progress is normalized by the runtime
- `Dots`: `rows`, `columns`, `mask`, `dot_radius`, `dot_gap`, `color`
- `Levels`: `values: [f32]`, `columns`, `spacing`, `min_fraction`, `color`
- `Grid`: fixed `rows` with column-major placement and `spacing`
- Styles: colors/tokens, font, padding, spacing, align/justify, grow, opacity,
  radius, border, reserved text `slots`, `height_fraction`
- Center-anchor layout: a `Row` with `center_symmetric: true` centers the child
  marked `anchor_center`
- Skins: nine-slice PNG/JPEG backgrounds with `slice`, `content_insets`,
  `outsets`, `scale`, and per-state image/opacity overrides
- Actions: a string `action` id or an IPC object (`hide_osd`, `socket`,
  `message`, `payload`) on nodes, resolved through `LayoutTree::hit_test`

Any node can have `id`, `style`, `action`, `visible`, `opacity`, `state` and
style overrides. `Panel` defaults to `Stack`; set `"layout": "row"` or
`"layout": "column"` to change it.

## UI spec example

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
          { "type": "Text", "text": { "$bind": "local.hm" }, "style": "bar.item" },
          { "type": "Dots", "rows": 3, "mask": { "$bits": [{ "$bind": "system.flags.microphone" }] } }
        ]
      }
    ]
  }
}
```

## Theme and skins

```json
{
  "colors": { "text": "rgba(255, 255, 255, 0.62)" },
  "styles": {
    "bar.item": {
      "color": "text",
      "font_size": 12,
      "font_weight": 600
    }
  },
  "skins": {
    "island.center": {
      "image": "skin.png",
      "scale": 2,
      "slice": { "left": 20, "right": 20, "top": 20, "bottom": 20 },
      "content_insets": { "left": 8, "right": 8, "top": 2, "bottom": 2 },
      "outsets": { "left": 6, "right": 6, "top": 6, "bottom": 6 }
    }
  }
}
```

- `scale`: image pixels per logical pixel (2 for 2x assets)
- `slice`: nine-slice corner sizes in logical pixels
- `content_insets`: where children are placed inside the node's body rect
- `outsets`: area outside the body rect; outsets are not part of hit testing
- `states`: per-state image/opacity overrides

Relative assets resolve against the theme file directory plus optional
`asset_root`.

## Preview

```bash
cargo run -p meta-ui --example render -- \
  crates/meta-ui/examples/demo/spec.json \
  crates/meta-ui/examples/demo/theme.json \
  /tmp/meta-ui-preview.png
```

## Host responsibilities

`meta-ui` does not create Wayland surfaces. The host owns:

- layer-shell surfaces, anchors, margins, output scale and input regions
- `wl_shm` buffers and commit/damage
- pointer events and translation of `LayoutTree::hit_test` into actions
- applying declared hosted-surface metadata and lifecycle

This keeps the runtime reusable for bars, OSDs, popups, HUDs and other simple
overlay tools.

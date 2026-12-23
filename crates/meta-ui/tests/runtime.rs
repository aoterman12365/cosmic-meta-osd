use image::{Rgba, RgbaImage};
use meta_ui::{Action, DataStore, NodeKind, Size, Template, Theme, UiRuntime, UiSpec};
use meta_gfx::Canvas;
use std::fs;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("meta-ui-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn rgba_at(canvas: &Canvas, x: u32, y: u32) -> [u8; 4] {
    let w = canvas.pixmap.width();
    let idx = ((y * w + x) * 4) as usize;
    let d = canvas.pixmap.data();
    [d[idx], d[idx + 1], d[idx + 2], d[idx + 3]]
}

#[test]
fn row_layout_uses_padding_spacing_and_explicit_sizes() {
    let theme = Theme::parse(
        r##"{
            "styles": {
                "row": { "spacing": 4, "padding_x": 4, "padding_y": 2 }
            }
        }"##,
        PathBuf::new(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "style": "row",
                "children": [
                    { "type": "Rectangle", "width": 10, "height": 6, "background": "#ff0000" },
                    { "type": "Rectangle", "width": 20, "height": 8, "background": "#00ff00" }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    assert_eq!(tree.root.kind, NodeKind::Row);
    assert!((tree.width - 42.0).abs() < 0.01, "width={}", tree.width);
    assert!((tree.height - 12.0).abs() < 0.01, "height={}", tree.height);
    let a = &tree.root.children[0].rect;
    let b = &tree.root.children[1].rect;
    assert!((a.x - 4.0).abs() < 0.01 && (a.y - 2.0).abs() < 0.01);
    assert!((a.w - 10.0).abs() < 0.01 && (a.h - 6.0).abs() < 0.01);
    assert!((b.x - 18.0).abs() < 0.01 && (b.y - 2.0).abs() < 0.01);
    assert!((b.w - 20.0).abs() < 0.01 && (b.h - 8.0).abs() < 0.01);
}

#[test]
fn grow_and_justify_work_in_fixed_row() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "width": 100,
                "height": 20,
                "children": [
                    { "type": "Rectangle", "width": 10, "height": 10 },
                    { "type": "Rectangle", "width": 10, "height": 10, "grow": 1 },
                    { "type": "Rectangle", "width": 10, "height": 10, "grow": 3 }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let a = &tree.root.children[0].rect;
    let b = &tree.root.children[1].rect;
    let c = &tree.root.children[2].rect;
    // Remaining 70px is split 1:3 between the two grow children.
    assert!((a.w - 10.0).abs() < 0.01);
    assert!((b.w - 27.5).abs() < 0.01, "b.w={}", b.w);
    assert!((c.w - 62.5).abs() < 0.01, "c.w={}", c.w);
    assert!((c.x - 37.5).abs() < 0.01, "c.x={}", c.x);
}

#[test]
fn skin_panel_adds_content_insets_and_visual_outsets() {
    let dir = temp_dir("skin");
    let mut img = RgbaImage::from_pixel(20, 20, Rgba([0, 0, 255, 255]));
    for y in 0..20 {
        for x in 0..20 {
            if x < 4 || x >= 16 || y < 4 || y >= 16 {
                img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
    }
    let png = dir.join("skin.png");
    img.save(&png).unwrap();
    let theme = Theme::parse(
        r##"{
            "skins": {
                "test.panel": {
                    "image": "skin.png",
                    "scale": 1,
                    "slice": { "left": 4, "right": 4, "top": 4, "bottom": 4 },
                    "content_insets": { "left": 3, "right": 3, "top": 3, "bottom": 3 },
                    "outsets": { "left": 2, "right": 2, "top": 2, "bottom": 2 }
                }
            }
        }"##,
        dir.clone(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Panel",
                "skin": "test.panel",
                "children": [
                    { "type": "Rectangle", "width": 10, "height": 5, "background": "#00ff00" }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    assert!((tree.width - 16.0).abs() < 0.01, "width={}", tree.width);
    assert!((tree.height - 11.0).abs() < 0.01, "height={}", tree.height);
    let child = &tree.root.children[0].rect;
    assert!((child.x - 3.0).abs() < 0.01 && (child.y - 3.0).abs() < 0.01);
    let vb = tree.visual_bounds;
    assert!(
        (vb.x + 2.0).abs() < 0.01
            && (vb.y + 2.0).abs() < 0.01
            && (vb.w - 20.0).abs() < 0.01
            && (vb.h - 15.0).abs() < 0.01,
        "visual_bounds={vb:?}"
    );

    let mut canvas = Canvas::new(32.0, 24.0).unwrap();
    rt.render_layout(&tree, &mut canvas, (2.0, 2.0), 1.0);
    // Visual rect starts at (-2,-2) root-relative; with origin (2,2) it is at 0,0.
    let top_left = rgba_at(&canvas, 0, 0);
    // Left center strip (logical 4.5, 5.5) is outside the child and inside
    // the stretched center slice, so it should come from the blue source.
    let center = rgba_at(&canvas, 9, 11);
    assert!(top_left[0] > 200 && top_left[2] < 50, "top_left={top_left:?}");
    assert!(center[2] > 200 && center[0] < 50, "center={center:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hit_test_prefers_child_action_then_parent_action() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Stack",
                "width": 100,
                "height": 50,
                "padding_x": 10,
                "padding_y": 10,
                "action": "root",
                "children": [
                    {
                        "type": "Rectangle",
                        "id": "child",
                        "width": 20,
                        "height": 20,
                        "action": "child"
                    }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let hit = tree.hit_test(15.0, 15.0).unwrap();
    assert_eq!(hit.action, Action::Id("child".into()));
    assert_eq!(hit.id.as_deref(), Some("child"));
    let hit = tree.hit_test(60.0, 25.0).unwrap();
    assert_eq!(hit.action, Action::Id("root".into()));
    assert!(tree.hit_test(200.0, 200.0).is_none());
}

#[test]
fn invisible_children_are_skipped() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "children": [
                    { "type": "Rectangle", "width": 10, "height": 10 },
                    { "type": "Rectangle", "width": 100, "height": 10, "visible": false }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    assert_eq!(tree.root.children.len(), 1);
    assert!((tree.width - 10.0).abs() < 0.01);
}

#[test]
fn bar_and_dots_render_basic_geometry() {
    let theme = Theme::parse(
        r##"{
            "colors": {
                "accent": "#ff0000",
                "dim": "#00ff00",
                "white": "#ffffff"
            }
        }"##,
        PathBuf::new(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Column",
                "spacing": 4,
                "children": [
                    {
                        "type": "Bar",
                        "width": 20,
                        "height": 4,
                        "value": 0.5,
                        "color": "accent",
                        "track_color": "dim",
                        "radius": 0
                    },
                    {
                        "type": "Dots",
                        "rows": 2,
                        "columns": 1,
                        "dot_radius": 2,
                        "dot_gap": 2,
                        "mask": 2,
                        "color": "white"
                    }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    // Bar 20x4 + spacing 4 + Dots 4x10 = 34x4? Dots is at y=8, height 10 -> total 18.
    assert!((tree.height - 18.0).abs() < 0.01, "height={}", tree.height);
    let mut canvas = Canvas::new(24.0, 22.0).unwrap();
    rt.render_layout(&tree, &mut canvas, (2.0, 2.0), 1.0);
    let left = rgba_at(&canvas, 4, 4);
    let right = rgba_at(&canvas, 36, 4);
    assert!(left[0] > 200 && left[1] < 50, "bar fill={left:?}");
    // The track color is multiplied by 0.18 alpha before premultiplication.
    assert!(right[3] > 0 && right[1] > right[0], "bar track={right:?}");
    // Second dot row (mask bit 1) is lit; first dot row is not.
    let unlit = rgba_at(&canvas, 8, 24);
    assert_eq!(unlit[3], 0, "unlit dot={unlit:?}");
    let lit = rgba_at(&canvas, 8, 36);
    assert!(lit[0] > 200 && lit[1] > 200, "dot={lit:?}");
}

#[test]
fn demo_assets_render_and_have_expected_bounds() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
    let theme = Theme::load(&dir.join("theme.json")).unwrap();
    let spec = UiSpec::parse(&fs::read_to_string(dir.join("spec.json")).unwrap()).unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    assert!(tree.visual_bounds.w > 80.0);
    assert!(tree.visual_bounds.h >= 30.0);
    let mut canvas = Canvas::new(tree.visual_bounds.w + 16.0, tree.visual_bounds.h + 16.0).unwrap();
    let origin = (
        8.0 - tree.visual_bounds.x,
        8.0 - tree.visual_bounds.y,
    );
    rt.render_layout(&tree, &mut canvas, origin, 1.0);
    // The capsule center should have received background pixels somewhere.
    let data = canvas.pixmap.data();
    assert!(data.chunks_exact(4).any(|px| px[3] > 80));
}

#[test]
fn image_fit_renders_into_rect() {
    let dir = temp_dir("image");
    let mut img = RgbaImage::new(2, 1);
    img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    img.put_pixel(1, 0, Rgba([0, 0, 255, 255]));
    img.save(dir.join("colors.png")).unwrap();
    let theme = Theme::parse(
        r##"{
            "asset_root": ".",
            "styles": {}
        }"##,
        dir.clone(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Image",
                "src": "colors.png",
                "width": 20,
                "height": 10,
                "fit": "stretch"
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    assert!((tree.width - 20.0).abs() < 0.01);
    assert!((tree.height - 10.0).abs() < 0.01);
    let mut canvas = Canvas::new(24.0, 14.0).unwrap();
    rt.render_layout(&tree, &mut canvas, (2.0, 2.0), 1.0);
    let left = rgba_at(&canvas, 6, 8);
    let right = rgba_at(&canvas, 40, 8);
    assert!(left[0] > 200 && left[2] < 50, "left={left:?}");
    assert!(right[2] > 200 && right[0] < 50, "right={right:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn skin_state_can_override_image() {
    let dir = temp_dir("skin-state");
    RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]))
        .save(dir.join("normal.png"))
        .unwrap();
    RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]))
        .save(dir.join("active.png"))
        .unwrap();
    let theme = Theme::parse(
        r##"{
            "skins": {
                "pill": {
                    "image": "normal.png",
                    "scale": 1,
                    "slice": { "left": 1, "right": 1, "top": 1, "bottom": 1 },
                    "states": {
                        "active": { "image": "active.png" }
                    }
                }
            }
        }"##,
        dir.clone(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Panel",
                "skin": "pill",
                "state": "active",
                "width": 8,
                "height": 8
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let mut canvas = Canvas::new(12.0, 12.0).unwrap();
    rt.render_layout(&tree, &mut canvas, (2.0, 2.0), 1.0);
    let px = rgba_at(&canvas, 12, 12);
    assert!(px[2] > 200 && px[0] < 50, "state image={px:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn slots_reserve_minimum_text_width() {
    let theme = Theme::parse(
        r##"{
            "styles": {
                "slot": {
                    "font_family": "Sans",
                    "font_size": 12,
                    "font_weight": 600,
                    "slots": 4,
                    "text_align": "center"
                }
            }
        }"##,
        PathBuf::new(),
    )
    .unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "children": [
                    { "type": "Text", "text": "1", "style": "slot" },
                    { "type": "Text", "text": "WW", "style": "slot" }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let a = &tree.root.children[0];
    let b = &tree.root.children[1];
    assert!((a.rect.w - b.rect.w).abs() < 0.01, "a={} b={}", a.rect.w, b.rect.w);
    assert!(a.rect.w > 20.0, "slot width={}", a.rect.w);
}

#[test]
fn centered_anchor_makes_row_symmetric() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "center_symmetric": true,
                "spacing": 10,
                "children": [
                    { "type": "Rectangle", "width": 10, "height": 10 },
                    { "type": "Rectangle", "width": 40, "height": 20, "anchor_center": true },
                    { "type": "Rectangle", "width": 20, "height": 10 }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    // Left extent = 40/2 + 10 + 10 = 40; right extent = 40/2 + 20 + 10 = 50.
    // Symmetric width = 100; anchor is centered at x=50 (body 30..70).
    assert!((tree.width - 100.0).abs() < 0.01, "width={}", tree.width);
    let left = &tree.root.children[0].rect;
    let mid = &tree.root.children[1].rect;
    let right = &tree.root.children[2].rect;
    assert!((mid.x - 30.0).abs() < 0.01, "mid.x={}", mid.x);
    assert!((left.x - 10.0).abs() < 0.01, "left.x={}", left.x);
    assert!((right.x - 80.0).abs() < 0.01, "right.x={}", right.x);
    assert!((left.x + left.w - (mid.x - 10.0)).abs() < 0.01);
}

#[test]
fn ipc_action_roundtrips_through_hit_test() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Stack",
                "width": 30,
                "height": 20,
                "action": {
                    "socket": "workspaces.sock",
                    "payload": { "action": "refresh" }
                }
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let hit = tree.hit_test(5.0, 5.0).unwrap();
    match hit.action {
        Action::Ipc(ipc) => {
            assert_eq!(ipc.socket.as_deref(), Some("workspaces.sock"));
            assert_eq!(ipc.payload.unwrap()["action"], "refresh");
        }
        other => panic!("unexpected action: {other:?}"),
    }
}

#[test]
fn stretch_and_height_fraction_layout() {
    let theme = Theme::parse("{}", PathBuf::new()).unwrap();
    let spec = UiSpec::parse(
        r##"{
            "version": 1,
            "root": {
                "type": "Row",
                "width": 100,
                "height": 40,
                "align": "center",
                "children": [
                    {
                        "type": "Stack",
                        "width": 10,
                        "height_fraction": 0.5,
                        "children": [{
                            "type": "Rectangle",
                            "width": 2,
                            "height_fraction": 1.0
                        }]
                    },
                    {
                        "type": "Rectangle",
                        "width": 20,
                        "align_self": "stretch"
                    }
                ]
            }
        }"##,
    )
    .unwrap();
    let mut rt = UiRuntime::new(theme);
    let tree = rt.layout(&spec, Size::default());
    let sep = &tree.root.children[0];
    let stretched = &tree.root.children[1];
    assert!((sep.rect.h - 20.0).abs() < 0.01, "sep.h={}", sep.rect.h);
    assert!((sep.rect.y - 10.0).abs() < 0.01, "sep.y={}", sep.rect.y);
    assert!((sep.children[0].rect.h - 20.0).abs() < 0.01);
    assert!((stretched.rect.h - 40.0).abs() < 0.01, "stretched.h={}", stretched.rect.h);
}

#[test]
fn template_compile_bind_repeat_and_if() {
    let source = serde_json::json!({
        "components": {
            "line": {
                "$if": { "$bind": "line.show" },
                "type": "Text",
                "text": { "$bind": "line.text" }
            }
        },
        "surfaces": {
            "test": {
                "type": "Column",
                "children": [
                    {
                        "$repeat": { "source": { "$bind": "lines.items" }, "as": "line" },
                        "$ref": "line"
                    }
                ]
            }
        }
    });
    let compiled = meta_ui::compile_template(&source).unwrap();
    assert_eq!(
        compiled["dependencies"]["test"],
        serde_json::json!(["lines"])
    );
    let template = Template::parse(&compiled.to_string()).unwrap();
    let mut data = DataStore::new();
    data.insert(
        "lines",
        serde_json::json!({
            "items": [
                { "text": "one", "show": true },
                { "text": "two", "show": false },
                { "text": "three", "show": true }
            ]
        }),
    );
    let spec = template.surface_spec("test", &data).unwrap().unwrap();
    let texts: Vec<&str> = spec
        .root
        .children
        .iter()
        .filter_map(|n| n.text.as_deref())
        .collect();
    assert_eq!(texts, vec!["one", "three"]);
}

#[test]
fn checked_in_template_is_compiled_from_source() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("examples/ui-source.json")).unwrap())
            .unwrap();
    let compiled = meta_ui::compile_template(&source).unwrap();
    let checked: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("examples/ui-template.json")).unwrap())
            .unwrap();
    assert_eq!(compiled, checked);
}

#[test]
fn template_helpers_format_flags_and_gradient() {
    let source = serde_json::json!({
        "components": {},
        "surfaces": {
            "test": {
                "type": "Column",
                "children": [
                    {
                        "type": "Text",
                        "text": {
                            "$format": {
                                "value": { "$bind": "metrics.cpu.value" },
                                "available": { "$bind": "metrics.cpu.available" },
                                "prefix": "C",
                                "suffix": "%",
                                "decimals": 0
                            }
                        }
                    },
                    {
                        "type": "Dots",
                        "mask": {
                            "$bits": [
                                { "$bind": "flags.microphone" },
                                { "$bind": "flags.notifications" },
                                { "$bind": "flags.volume" }
                            ]
                        }
                    },
                    {
                        "type": "Panel",
                        "background_gradient": {
                            "$gradient": {
                                "colors": { "$bind": "media.palette" },
                                "base": "rgb(18, 19, 24)",
                                "mix": 0.42,
                                "angle": 135,
                                "opacity": 0.92
                            }
                        }
                    },
                    {
                        "type": "Text",
                        "text": { "$first_upper": { "$bind": "tray.items.0.id" } }
                    }
                ]
            }
        }
    });
    let compiled = meta_ui::compile_template(&source).unwrap();
    let template = Template::parse(&compiled.to_string()).unwrap();
    let mut data = DataStore::new();
    data.insert(
        "metrics",
        serde_json::json!({ "cpu": { "available": true, "value": 42.4 } }),
    );
    data.insert(
        "flags",
        serde_json::json!({ "microphone": false, "notifications": true, "volume": true }),
    );
    data.insert("media", serde_json::json!({ "palette": ["#ff0000", "#0000ff"] }));
    data.insert("tray", serde_json::json!({ "items": [{ "id": "fcitx" }] }));
    let spec = template.surface_spec("test", &data).unwrap().unwrap();
    assert_eq!(spec.root.children[0].text.as_deref(), Some("C42%"));
    assert_eq!(spec.root.children[1].mask, Some(6));
    assert!(spec.root.children[2].props.background_gradient.is_some());
    assert_eq!(spec.root.children[3].text.as_deref(), Some("Fcitx"));
}

#[test]
fn hosted_surface_metadata_is_compiled_and_parsed() {
    let source = serde_json::json!({
        "components": {},
        "surfaces": {
            "extra": {
                "surface": {
                    "namespace": "test-extra",
                    "layer": "top",
                    "anchor": ["top", "left"],
                    "margin": { "top": 4, "left": 8 },
                    "exclusive_zone": 0,
                    "input": "none"
                },
                "root": {
                    "type": "Text",
                    "text": { "$bind": "metrics.cpu.value" }
                }
            }
        }
    });
    let compiled = meta_ui::compile_template(&source).unwrap();
    assert_eq!(compiled["dependencies"]["extra"], serde_json::json!(["metrics"]));
    let template = Template::parse(&compiled.to_string()).unwrap();
    assert_eq!(template.hosted_surface_names(), vec!["extra"]);
    let decl = template.surface_decl("extra").unwrap();
    assert_eq!(decl.namespace.as_deref(), Some("test-extra"));
    assert!(decl.anchor_top && decl.anchor_left && !decl.anchor_bottom && !decl.anchor_right);
    assert_eq!(decl.margin_top, 4.0);
    assert_eq!(decl.margin_left, 8.0);
    assert_eq!(decl.layer, "top");
    assert_eq!(decl.input, "none");
    let mut data = DataStore::new();
    data.insert("metrics", serde_json::json!({ "cpu": { "value": "7" } }));
    let spec = template.surface_spec("extra", &data).unwrap().unwrap();
    assert_eq!(spec.root.text.as_deref(), Some("7"));
}

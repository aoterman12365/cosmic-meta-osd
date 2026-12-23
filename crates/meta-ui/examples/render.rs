use meta_ui::{Size, Theme, UiRuntime, UiSpec};
use osd_core::Canvas;
use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: {} <spec.json> <theme.json> <out.png>", args[0]);
        std::process::exit(2);
    }
    let spec_text = fs::read_to_string(&args[1]).unwrap_or_else(|e| {
        eprintln!("read {}: {e}", args[1]);
        std::process::exit(1);
    });
    let spec = UiSpec::parse(&spec_text).unwrap_or_else(|e| {
        eprintln!("parse {}: {e}", args[1]);
        std::process::exit(1);
    });
    let theme = Theme::load(Path::new(&args[2])).unwrap_or_else(|e| {
        eprintln!("theme {}: {e}", args[2]);
        std::process::exit(1);
    });

    let mut runtime = UiRuntime::new(theme);
    let tree = runtime.layout(&spec, Size::default());
    let vb = tree.visual_bounds;
    let margin = 8.0f32;
    let w = (vb.w + margin * 2.0).max(8.0);
    let h = (vb.h + margin * 2.0).max(8.0);
    let mut canvas = Canvas::new(w, h).expect("allocate canvas");
    let origin = (margin - vb.x, margin - vb.y);
    runtime.render_layout(&tree, &mut canvas, origin, 1.0);

    let pw = canvas.pixmap.width();
    let ph = canvas.pixmap.height();
    let raw = canvas.pixmap.take_demultiplied();
    let img = image::RgbaImage::from_raw(pw, ph, raw).expect("image buffer");
    img.save(&args[3]).unwrap_or_else(|e| {
        eprintln!("save {}: {e}", args[3]);
        std::process::exit(1);
    });
    println!(
        "rendered {}x{} logical ({}x{} px) -> {}; visual_bounds=({:.1},{:.1},{:.1},{:.1})",
        w, h, pw, ph, args[3], vb.x, vb.y, vb.w, vb.h
    );
}

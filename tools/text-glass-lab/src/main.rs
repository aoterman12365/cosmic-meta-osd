use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use image::{RgbaImage, imageops::FilterType};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct TextMask {
    w: usize,
    h: usize,
    data: Vec<f32>,
}

struct TextRenderer {
    fs: FontSystem,
    cache: SwashCache,
}

impl TextRenderer {
    fn new() -> Self {
        Self {
            fs: FontSystem::new(),
            cache: SwashCache::new(),
        }
    }

    fn render_mask(&mut self, text: &str, size_px: f32, weight: u16) -> TextMask {
        let metrics = Metrics::new(size_px, (size_px * 1.3).max(1.0));
        let mut buffer = Buffer::new(&mut self.fs, metrics);
        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .weight(Weight(weight));
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        let mut glyphs: Vec<(i32, i32, f32)> = Vec::new();
        {
            let cache = &mut self.cache;
            let fs = &mut self.fs;
            buffer.draw(fs, cache, Color::rgba(255, 255, 255, 255), |gx, gy, _gw, _gh, c| {
                let (_, _, _, a) = c.as_rgba_tuple();
                if a > 0 {
                    glyphs.push((gx, gy, a as f32 / 255.0));
                }
            });
        }
        if glyphs.is_empty() {
            return TextMask { w: 1, h: 1, data: vec![0.0] };
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (gx, gy, _) in &glyphs {
            min_x = min_x.min(*gx);
            min_y = min_y.min(*gy);
            max_x = max_x.max(*gx);
            max_y = max_y.max(*gy);
        }
        let w = (max_x - min_x + 1) as usize;
        let h = (max_y - min_y + 1) as usize;
        let mut data = vec![0.0f32; w * h];
        for (gx, gy, a) in glyphs {
            let lx = (gx - min_x) as usize;
            let ly = (gy - min_y) as usize;
            if lx < w && ly < h {
                let idx = ly * w + lx;
                data[idx] = 1.0 - (1.0 - data[idx]) * (1.0 - a);
            }
        }
        TextMask { w, h, data }
    }
}

fn blend(bg: &mut [u8], idx: usize, rgb: [f32; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    for c in 0..3 {
        bg[idx + c] = ((rgb[c] * 255.0) * a + bg[idx + c] as f32 * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    bg[idx + 3] = 255;
}

fn draw_mask(bg: &mut [u8], cw: usize, ch: usize, mask: &TextMask, x: i32, y: i32, rgb: [f32; 3], alpha: f32) {
    for my in 0..mask.h {
        let dy = y + my as i32;
        if dy < 0 || dy >= ch as i32 {
            continue;
        }
        for mx in 0..mask.w {
            let dx = x + mx as i32;
            if dx < 0 || dx >= cw as i32 {
                continue;
            }
            let m = mask.data[my * mask.w + mx];
            if m <= 0.0 {
                continue;
            }
            let idx = (dy as usize * cw + dx as usize) * 4;
            blend(bg, idx, rgb, m * alpha);
        }
    }
}

fn box_blur(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return src.to_vec();
    }
    let r = radius as i32;
    let mut tmp = vec![0.0f32; w * h];
    let mut out = vec![0.0f32; w * h];
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let mut sum = 0.0f32;
        for k in -r..=r {
            let x = k;
            if x >= 0 && x < w as i32 {
                sum += src[y * w + x as usize];
            }
        }
        for x in 0..w {
            tmp[y * w + x] = sum * norm;
            let out_x = x as i32 - r;
            let in_x = x as i32 + r + 1;
            if out_x >= 0 && out_x < w as i32 {
                sum -= src[y * w + out_x as usize];
            }
            if in_x >= 0 && in_x < w as i32 {
                sum += src[y * w + in_x as usize];
            }
        }
    }
    for x in 0..w {
        let mut sum = 0.0f32;
        for k in -r..=r {
            let y = k;
            if y >= 0 && y < h as i32 {
                sum += tmp[y as usize * w + x];
            }
        }
        for y in 0..h {
            out[y * w + x] = sum * norm;
            let out_y = y as i32 - r;
            let in_y = y as i32 + r + 1;
            if out_y >= 0 && out_y < h as i32 {
                sum -= tmp[out_y as usize * w + x];
            }
            if in_y >= 0 && in_y < h as i32 {
                sum += tmp[in_y as usize * w + x];
            }
        }
    }
    out
}

fn blur3(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.05 {
        return src.to_vec();
    }
    let radius = (sigma * 1.35).round().max(1.0) as usize;
    let a = box_blur(src, w, h, radius);
    let b = box_blur(&a, w, h, radius);
    box_blur(&b, w, h, radius)
}

fn shift_mask(src: &[f32], w: usize, h: usize, dx: f32, dy: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let sy = y as f32 - dy;
        let y0 = sy.floor() as i32;
        let fy = sy - y0 as f32;
        for x in 0..w {
            let sx = x as f32 - dx;
            let x0 = sx.floor() as i32;
            let fx = sx - x0 as f32;
            let sample = |px: i32, py: i32| -> f32 {
                if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                    0.0
                } else {
                    src[py as usize * w + px as usize]
                }
            };
            let v00 = sample(x0, y0);
            let v10 = sample(x0 + 1, y0);
            let v01 = sample(x0, y0 + 1);
            let v11 = sample(x0 + 1, y0 + 1);
            out[y * w + x] = v00 * (1.0 - fx) * (1.0 - fy)
                + v10 * fx * (1.0 - fy)
                + v01 * (1.0 - fx) * fy
                + v11 * fx * fy;
        }
    }
    out
}

fn blur_rgb(bg: &[u8], w: usize, h: usize, sigma: f32) -> Vec<u8> {
    let mut out = bg.to_vec();
    for c in 0..3 {
        let plane: Vec<f32> = (0..w * h).map(|i| bg[i * 4 + c] as f32 / 255.0).collect();
        let blurred = blur3(&plane, w, h, sigma);
        for i in 0..w * h {
            out[i * 4 + c] = (blurred[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Style {
    name: &'static str,
    shadow: Option<(f32, f32, f32, f32)>, // sigma, dx, dy, alpha
    glow: Option<(f32, f32)>,             // sigma, alpha (white)
    frost_sigma: Option<f32>,
    frost_alpha: f32,
    fill_top: f32,
    fill_bottom: f32,
    fill_rgb: [f32; 3],
    bevel_sigma: f32,
    bevel_light: f32,
    bevel_dark: f32,
    bevel_gain: f32,
}

fn apply_style(
    bg: &mut [u8],
    original_bg: &[u8],
    w: usize,
    h: usize,
    mask: &[f32],
    y_min: usize,
    y_max: usize,
    style: Style,
) {
    let mut frosted_bg: Option<Vec<u8>> = None;
    if let Some(sigma) = style.frost_sigma {
        frosted_bg = Some(blur_rgb(original_bg, w, h, sigma));
    }
    if let Some((sigma, alpha)) = style.glow {
        let blurred = blur3(mask, w, h, sigma);
        for i in 0..w * h {
            let a = blurred[i] * alpha;
            if a > 0.001 {
                blend(bg, i * 4, [1.0, 1.0, 1.0], a);
            }
        }
    }
    if let Some((sigma, dx, dy, alpha)) = style.shadow {
        let blurred = blur3(mask, w, h, sigma);
        let shifted = shift_mask(&blurred, w, h, dx, dy);
        for i in 0..w * h {
            let a = shifted[i] * alpha;
            if a > 0.001 {
                blend(bg, i * 4, [0.0, 0.0, 0.0], a);
            }
        }
    }
    if let Some(ref fb) = frosted_bg {
        for i in 0..w * h {
            let m = mask[i];
            if m > 0.001 {
                let src = [
                    fb[i * 4] as f32 / 255.0,
                    fb[i * 4 + 1] as f32 / 255.0,
                    fb[i * 4 + 2] as f32 / 255.0,
                ];
                blend(bg, i * 4, src, m * style.frost_alpha);
            }
        }
    }
    let span = (y_max.saturating_sub(y_min)).max(1) as f32;
    for y in 0..h {
        let t = ((y.saturating_sub(y_min)) as f32 / span).clamp(0.0, 1.0);
        let alpha = style.fill_top + (style.fill_bottom - style.fill_top) * t;
        if alpha <= 0.001 {
            continue;
        }
        for x in 0..w {
            let m = mask[y * w + x];
            if m > 0.001 {
                blend(bg, (y * w + x) * 4, style.fill_rgb, m * alpha);
            }
        }
    }
    if style.bevel_light > 0.001 || style.bevel_dark > 0.001 {
        let soft = blur3(mask, w, h, style.bevel_sigma);
        let sample = |x: i32, y: i32| -> f32 {
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                0.0
            } else {
                soft[y as usize * w + x as usize]
            }
        };
        for y in 0..h {
            for x in 0..w {
                let m = mask[y * w + x];
                if m <= 0.001 {
                    continue;
                }
                let gx = sample(x as i32 + 1, y as i32) - sample(x as i32 - 1, y as i32);
                let gy = sample(x as i32, y as i32 + 1) - sample(x as i32, y as i32 - 1);
                let lit = (gx * 0.707 + gy * 0.707) * style.bevel_gain;
                let pos = lit.clamp(0.0, 1.0) * m;
                let neg = (-lit).clamp(0.0, 1.0) * m;
                if pos > 0.001 {
                    blend(bg, (y * w + x) * 4, [1.0, 1.0, 1.0], pos * style.bevel_light);
                }
                if neg > 0.001 {
                    blend(bg, (y * w + x) * 4, [0.0, 0.0, 0.0], neg * style.bevel_dark);
                }
            }
        }
    }
}

fn solid_bg(w: usize, h: usize, rgb: [f32; 3]) -> Vec<u8> {
    let mut bg = vec![0u8; w * h * 4];
    for i in 0..w * h {
        for c in 0..3 {
            bg[i * 4 + c] = (rgb[c] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        bg[i * 4 + 3] = 255;
    }
    bg
}

fn complex_bg(w: usize, h: usize) -> Vec<u8> {
    let mut bg = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let r = (0.45 + 0.35 * (fx * 4.0 + fy * 1.5).sin()).clamp(0.0, 1.0);
            let g = (0.35 + 0.35 * (fx * 2.0 - fy * 3.0 + 1.2).sin()).clamp(0.0, 1.0);
            let b = (0.50 + 0.40 * (fx * 1.4 + fy * 4.0 + 2.2).cos()).clamp(0.0, 1.0);
            let stripe = if ((x / 22) + (y / 18)) % 5 == 0 { 0.20 } else { 0.0 };
            let idx = (y * w + x) * 4;
            bg[idx] = ((r * (1.0 - stripe)) * 255.0) as u8;
            bg[idx + 1] = ((g * (1.0 - stripe * 0.5)) * 255.0) as u8;
            bg[idx + 2] = ((b * (1.0 - stripe * 0.3)) * 255.0) as u8;
            bg[idx + 3] = 255;
        }
    }
    bg
}

fn text_ui_bg(w: usize, h: usize, dark: bool, tr: &mut TextRenderer) -> Vec<u8> {
    let mut bg = if dark {
        solid_bg(w, h, [0.07, 0.085, 0.11])
    } else {
        solid_bg(w, h, [0.96, 0.94, 0.90])
    };
    let lines = [
        ("The quick brown fox jumps over the lazy dog.", [0.88, 0.90, 0.95], [0.15, 0.16, 0.20]),
        ("fn render_bar() -> Result<(), Error> {", [1.0, 0.78, 0.36], [0.20, 0.14, 0.08]),
        ("let contrast = edge_light + edge_dark;", [0.58, 0.86, 1.0], [0.10, 0.18, 0.28]),
        ("通知中心：点击 tray 打开控制面板", [0.72, 0.92, 0.72], [0.10, 0.25, 0.12]),
        ("The bar text should not steal attention.", [0.88, 0.90, 0.95], [0.15, 0.16, 0.20]),
        ("if let Some(style) = config.text_fx { ... }", [1.0, 0.62, 0.62], [0.30, 0.10, 0.10]),
        ("window background: photo / document / terminal", [0.75, 0.75, 0.80], [0.25, 0.25, 0.28]),
        ("This line sits directly behind the clock.", [0.88, 0.90, 0.95], [0.15, 0.16, 0.20]),
    ];
    let line_h = (h as f32 / (lines.len() as f32 + 1.0)).max(12.0);
    let size = (line_h * 0.62).clamp(8.0, 14.0);
    for (i, (text, c_dark, c_light)) in lines.iter().enumerate() {
        let mask = tr.render_mask(text, size, 400);
        let y = ((i as f32 + 0.5) * line_h - mask.h as f32 * 0.5).round() as i32;
        let rgb = if dark { *c_dark } else { *c_light };
        draw_mask(&mut bg, w, h, &mask, 8, y, rgb, if dark { 0.92 } else { 0.88 });
    }
    bg
}

fn real_image_bg(path: &Path, w: usize, h: usize) -> Option<Vec<u8>> {
    let img = image::open(path).ok()?;
    let img = img.resize_to_fill(w as u32, h as u32, FilterType::Lanczos3).to_rgba8();
    Some(img.into_raw())
}

fn make_bg(kind: usize, w: usize, h: usize, tr: &mut TextRenderer, image_path: Option<&Path>) -> Vec<u8> {
    match kind {
        0 => solid_bg(w, h, [0.06, 0.07, 0.09]),
        1 => solid_bg(w, h, [0.95, 0.95, 0.93]),
        2 => solid_bg(w, h, [0.47, 0.47, 0.47]),
        3 => complex_bg(w, h),
        4 => text_ui_bg(w, h, true, tr),
        5 => text_ui_bg(w, h, false, tr),
        _ => image_path
            .and_then(|p| real_image_bg(p, w, h))
            .unwrap_or_else(|| {
                let mut bg = complex_bg(w, h);
                let mask = tr.render_mask("subtitle 12:34 字幕", 15.0, 600);
                draw_mask(&mut bg, w, h, &mask, 120, h as i32 - 38, [1.0, 1.0, 1.0], 0.9);
                bg
            }),
    }
}

fn center_mask(mask: &TextMask, w: usize, h: usize, y_shift: i32) -> Option<(Vec<f32>, i32, i32)> {
    if mask.w > w || mask.h > h {
        return None;
    }
    let x = (w - mask.w) as i32 / 2;
    let y = ((h - mask.h) as i32 / 2 + y_shift).max(0);
    let mut cell = vec![0.0f32; w * h];
    for my in 0..mask.h {
        let dy = y + my as i32;
        if dy < 0 || dy >= h as i32 {
            continue;
        }
        for mx in 0..mask.w {
            let dx = x + mx as i32;
            if dx < 0 || dx >= w as i32 {
                continue;
            }
            cell[dy as usize * w + dx as usize] = mask.data[my * mask.w + mx];
        }
    }
    Some((cell, x, y))
}

fn styles() -> Vec<Style> {
    vec![
        Style {
            name: "Current (white + shadow)",
            shadow: Some((1.5, 0.0, 1.0, 0.42)),
            glow: None,
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.62,
            fill_bottom: 0.62,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 1.0,
            bevel_light: 0.0,
            bevel_dark: 0.0,
            bevel_gain: 0.0,
        },
        Style {
            name: "Lockscreen Glass",
            shadow: Some((2.4, 0.0, 1.2, 0.36)),
            glow: None,
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.82,
            fill_bottom: 0.38,
            fill_rgb: [0.97, 0.99, 1.0],
            bevel_sigma: 1.1,
            bevel_light: 0.55,
            bevel_dark: 0.42,
            bevel_gain: 4.0,
        },
        Style {
            name: "Dual-Edge Glass",
            shadow: Some((2.6, 0.0, 0.8, 0.52)),
            glow: None,
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.24,
            fill_bottom: 0.12,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 1.0,
            bevel_light: 0.95,
            bevel_dark: 0.72,
            bevel_gain: 4.5,
        },
        Style {
            name: "3D Bevel Glass",
            shadow: Some((2.0, 0.0, 1.0, 0.30)),
            glow: None,
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.50,
            fill_bottom: 0.14,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 1.4,
            bevel_light: 1.0,
            bevel_dark: 0.80,
            bevel_gain: 4.8,
        },
        Style {
            name: "Rim-Only Glass",
            shadow: Some((1.6, 0.0, 0.6, 0.40)),
            glow: None,
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.07,
            fill_bottom: 0.04,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 0.9,
            bevel_light: 0.82,
            bevel_dark: 0.72,
            bevel_gain: 4.5,
        },
        Style {
            name: "Frosted (simulated blur)",
            shadow: Some((1.6, 0.0, 0.8, 0.25)),
            glow: None,
            frost_sigma: Some(4.0),
            frost_alpha: 0.82,
            fill_top: 0.24,
            fill_bottom: 0.10,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 1.0,
            bevel_light: 0.32,
            bevel_dark: 0.25,
            bevel_gain: 3.5,
        },
        Style {
            name: "Glow Control",
            shadow: None,
            glow: Some((3.4, 0.58)),
            frost_sigma: None,
            frost_alpha: 0.0,
            fill_top: 0.32,
            fill_bottom: 0.18,
            fill_rgb: [1.0, 1.0, 1.0],
            bevel_sigma: 1.0,
            bevel_light: 0.0,
            bevel_dark: 0.0,
            bevel_gain: 0.0,
        },
    ]
}

fn build_sheet(
    path: &Path,
    cell_w: usize,
    cell_h: usize,
    text_px: f32,
    bg_kinds: &[usize],
    styles: &[Style],
    tr: &mut TextRenderer,
    image_path: Option<&Path>,
) {
    let label_w = 190usize;
    let header_h = 42usize;
    let cols = bg_kinds.len();
    let rows = styles.len();
    let sheet_w = label_w + cols * cell_w;
    let sheet_h = header_h + rows * cell_h;
    let mut sheet = solid_bg(sheet_w, sheet_h, [0.035, 0.04, 0.05]);
    let bg_names = [
        "Dark solid",
        "Light solid",
        "Mid gray",
        "Complex color",
        "Dark text UI",
        "Light text UI",
        "Real image + text",
    ];
    for (ci, &kind) in bg_kinds.iter().enumerate() {
        let mask = tr.render_mask(bg_names[kind], 13.0, 500);
        let x = (label_w + ci * cell_w + 8) as i32;
        let y = ((header_h - mask.h) / 2) as i32;
        draw_mask(&mut sheet, sheet_w, sheet_h, &mask, x, y, [0.78, 0.82, 0.90], 0.95);
    }
    let time_mask = tr.render_mask("12:34", text_px, 600);
    for (ri, style) in styles.iter().enumerate() {
        let row_y = header_h + ri * cell_h;
        let sm = tr.render_mask(style.name, 12.5, 500);
        let ly = row_y + (cell_h - sm.h) / 2;
        draw_mask(&mut sheet, sheet_w, sheet_h, &sm, 10, ly as i32, [0.88, 0.90, 0.95], 0.95);
        for (ci, &kind) in bg_kinds.iter().enumerate() {
            let mut cell = make_bg(kind, cell_w, cell_h, tr, image_path);
            let original = cell.clone();
            // center the text vertically a little above center so it crosses UI lines
            let (cell_mask, _tx, ty) = center_mask(&time_mask, cell_w, cell_h, -2).unwrap();
            let y_min = ((ty.max(0)) as usize).min(cell_h - 1);
            let y_max = (ty as usize + time_mask.h).min(cell_h);
            apply_style(
                &mut cell,
                &original,
                cell_w,
                cell_h,
                &cell_mask,
                if ty < 0 { 0 } else { ty as usize },
                y_max.max(y_min + 1),
                *style,
            );
            // copy cell
            let x0 = label_w + ci * cell_w;
            for cy in 0..cell_h {
                for cx in 0..cell_w {
                    let src = (cy * cell_w + cx) * 4;
                    let dst = ((row_y + cy) * sheet_w + x0 + cx) * 4;
                    sheet[dst..dst + 4].copy_from_slice(&cell[src..src + 4]);
                }
            }
        }
    }
    // subtle cell grid
    for x in (0..=sheet_w).step_by(1) {
        let _ = x;
    }
    for ci in 0..=cols {
        let x = (label_w + ci * cell_w).saturating_sub(1).min(sheet_w - 1);
        for y in 0..sheet_h {
            let idx = (y * sheet_w + x) * 4;
            blend(&mut sheet, idx, [0.35, 0.38, 0.45], 0.45);
        }
    }
    for ri in 0..=rows {
        let y = (header_h + ri * cell_h).saturating_sub(1).min(sheet_h - 1);
        for x in 0..sheet_w {
            let idx = (y * sheet_w + x) * 4;
            blend(&mut sheet, idx, [0.35, 0.38, 0.45], 0.45);
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    RgbaImage::from_raw(sheet_w as u32, sheet_h as u32, sheet)
        .unwrap()
        .save(path)
        .unwrap();
    println!("wrote {}", path.display());
}


const DIGITS: [[&str; 5]; 10] = [
    ["111", "101", "101", "101", "111"],
    ["010", "110", "010", "010", "111"],
    ["111", "001", "111", "100", "111"],
    ["111", "001", "111", "001", "111"],
    ["101", "101", "111", "001", "001"],
    ["111", "100", "111", "001", "111"],
    ["111", "100", "111", "101", "111"],
    ["111", "001", "010", "010", "010"],
    ["111", "101", "111", "101", "111"],
    ["111", "101", "111", "001", "111"],
];
const ICON_CPU: [&str; 5] = ["10101", "11111", "10001", "11111", "10101"];
const ICON_MEM: [&str; 5] = ["11111", "00000", "11111", "00000", "11111"];
const ICON_TEMP: [&str; 5] = ["00100", "00100", "00100", "01110", "01110"];

fn dot(bg: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, radius: f32, rgb: [f32; 3], alpha: f32) {
    let x0 = (cx - radius - 1.0).floor() as i32;
    let x1 = (cx + radius + 1.0).ceil() as i32;
    let y0 = (cy - radius - 1.0).floor() as i32;
    let y1 = (cy + radius + 1.0).ceil() as i32;
    for y in y0.max(0)..=y1.min(h as i32 - 1) {
        for x in x0.max(0)..=x1.min(w as i32 - 1) {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend(bg, (y as usize * w + x as usize) * 4, rgb, alpha * cov);
            }
        }
    }
}

fn draw_dot_bitmap(
    bg: &mut [u8], w: usize, h: usize, rows: &[&str], x0: f32, y0: f32,
    pitch: f32, radius: f32, rgb: [f32; 3], alpha: f32,
) {
    for (r, row) in rows.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            if ch != '1' {
                continue;
            }
            let cx = x0 + c as f32 * pitch + pitch * 0.5;
            let cy = y0 + r as f32 * pitch + pitch * 0.5;
            dot(bg, w, h, cx, cy, radius, rgb, alpha);
        }
    }
}

fn dot_number(
    bg: &mut [u8], w: usize, h: usize, text: &str, x0: f32, y0: f32,
    pitch: f32, radius: f32, rgb: [f32; 3], alpha: f32,
) {
    let mut x = x0;
    for ch in text.chars() {
        if let Some(d) = ch.to_digit(10) {
            let rows: Vec<&str> = DIGITS[d as usize].iter().copied().collect();
            draw_dot_bitmap(bg, w, h, &rows, x, y0, pitch, radius, rgb, alpha);
            x += pitch * 3.9;
        }
    }
}

fn row2_width(pitch: f32) -> f32 {
    // 3 groups: icon(5) + gap(1.4) + two digits(2*3.9) = 14.2 * pitch, plus 2 gaps of 2.2
    (14.2 * 3.0 + 2.2 * 2.0) * pitch
}

fn draw_route_dot_digits(bg: &mut [u8], w: usize, h: usize, pitch: f32, radius: f32) {
    let groups = [
        (&ICON_CPU[..], "03"),
        (&ICON_MEM[..], "04"),
        (&ICON_TEMP[..], "46"),
    ];
    let total = row2_width(pitch);
    let mut x = (w as f32 - total) * 0.5;
    let y = (h as f32 - 5.0 * pitch) * 0.5;
    for (icon, num) in groups {
        draw_dot_bitmap(bg, w, h, icon, x, y, pitch, radius, [1.0, 1.0, 1.0], 0.78);
        x += 6.4 * pitch;
        dot_number(bg, w, h, num, x, y, pitch, radius, [1.0, 1.0, 1.0], 0.78);
        x += 2.0 * 3.9 * pitch + 2.2 * pitch;
    }
}

fn draw_route_dot_gauges(bg: &mut [u8], w: usize, h: usize, pitch: f32, radius: f32) {
    let groups = [
        (&ICON_CPU[..], 3usize),
        (&ICON_MEM[..], 4usize),
        (&ICON_TEMP[..], 6usize),
    ];
    let group_w = 14.0 * pitch;
    let total = group_w * 3.0 + 2.0 * 2.2 * pitch;
    let mut x = (w as f32 - total) * 0.5;
    let y = (h as f32 - 5.0 * pitch) * 0.5;
    let gauge_y = y + 2.0 * pitch + pitch * 0.5;
    for (icon, filled) in groups {
        draw_dot_bitmap(bg, w, h, icon, x, y, pitch, radius, [1.0, 1.0, 1.0], 0.72);
        let gx = x + 6.4 * pitch;
        for i in 0..8 {
            let cx = gx + i as f32 * pitch * 1.18 + pitch * 0.5;
            let a = if i < filled { 0.88 } else { 0.20 };
            dot(bg, w, h, cx, gauge_y, radius, [1.0, 1.0, 1.0], a);
        }
        x += group_w + 2.2 * pitch;
    }
}

fn build_dot_sheet(
    path: &Path,
    cell_w: usize,
    cell_h: usize,
    text_px: f32,
    bg_kinds: &[usize],
    tr: &mut TextRenderer,
    image_path: Option<&Path>,
) {
    let label_w = 220usize;
    let header_h = 42usize;
    let cols = bg_kinds.len();
    let rows = 4usize;
    let sheet_w = label_w + cols * cell_w;
    let sheet_h = header_h + rows * cell_h;
    let mut sheet = solid_bg(sheet_w, sheet_h, [0.035, 0.04, 0.05]);
    let bg_names = [
        "Dark solid",
        "Light solid",
        "Mid gray",
        "Complex color",
        "Dark text UI",
        "Light text UI",
        "Real image + text",
    ];
    for (ci, &kind) in bg_kinds.iter().enumerate() {
        let mask = tr.render_mask(bg_names[kind], 13.0, 500);
        let x = (label_w + ci * cell_w + 8) as i32;
        let y = ((header_h - mask.h) / 2) as i32;
        draw_mask(&mut sheet, sheet_w, sheet_h, &mask, x, y, [0.78, 0.82, 0.90], 0.95);
    }
    let labels = [
        "Current solid text",
        "1. Braille Unicode",
        "2. Dot digits + dot icons",
        "3. Dot icons + gauges (no digits)",
    ];
    let pitch = (text_px * 0.145).max(2.0);
    let radius = (pitch * 0.36).max(0.7);
    let control_mask = tr.render_mask("C 03  R 04  T 46", text_px, 600);
    let braille_mask = tr.render_mask("⠉ ⠼⠚⠉  ⠗ ⠼⠚⠙  ⠞ ⠼⠙⠋", text_px, 400);
    for (ri, label) in labels.iter().enumerate() {
        let row_y = header_h + ri * cell_h;
        let sm = tr.render_mask(label, 12.5, 500);
        let ly = row_y + (cell_h - sm.h) / 2;
        draw_mask(&mut sheet, sheet_w, sheet_h, &sm, 10, ly as i32, [0.88, 0.90, 0.95], 0.95);
        for (ci, &kind) in bg_kinds.iter().enumerate() {
            let mut cell = make_bg(kind, cell_w, cell_h, tr, image_path);
            match ri {
                0 => {
                    let x = (cell_w as i32 - control_mask.w as i32) / 2;
                    let y = (cell_h as i32 - control_mask.h as i32) / 2;
                    draw_mask(&mut cell, cell_w, cell_h, &control_mask, x, y, [1.0, 1.0, 1.0], 0.62);
                }
                1 => {
                    let x = (cell_w as i32 - braille_mask.w as i32) / 2;
                    let y = (cell_h as i32 - braille_mask.h as i32) / 2;
                    draw_mask(&mut cell, cell_w, cell_h, &braille_mask, x, y, [1.0, 1.0, 1.0], 0.82);
                }
                2 => draw_route_dot_digits(&mut cell, cell_w, cell_h, pitch, radius),
                _ => draw_route_dot_gauges(&mut cell, cell_w, cell_h, pitch, radius),
            }
            let x0 = label_w + ci * cell_w;
            for cy in 0..cell_h {
                for cx in 0..cell_w {
                    let src = (cy * cell_w + cx) * 4;
                    let dst = ((row_y + cy) * sheet_w + x0 + cx) * 4;
                    sheet[dst..dst + 4].copy_from_slice(&cell[src..src + 4]);
                }
            }
        }
    }
    for ci in 0..=cols {
        let x = (label_w + ci * cell_w).saturating_sub(1).min(sheet_w - 1);
        for y in 0..sheet_h {
            let idx = (y * sheet_w + x) * 4;
            blend(&mut sheet, idx, [0.35, 0.38, 0.45], 0.45);
        }
    }
    for ri in 0..=rows {
        let y = (header_h + ri * cell_h).saturating_sub(1).min(sheet_h - 1);
        for x in 0..sheet_w {
            let idx = (y * sheet_w + x) * 4;
            blend(&mut sheet, idx, [0.35, 0.38, 0.45], 0.45);
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    RgbaImage::from_raw(sheet_w as u32, sheet_h as u32, sheet)
        .unwrap()
        .save(path)
        .unwrap();
    println!("wrote {}", path.display());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut image_path: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from("/tmp/opencode/text-glass-lab");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--image" if i + 1 < args.len() => {
                image_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => i += 1,
        }
    }
    if image_path.is_none() {
        for cand in [
            "/tmp/opencode/media-tui.png",
            "/tmp/opencode/osd-real-preview.png",
        ] {
            let p = Path::new(cand);
            if p.is_file() {
                image_path = Some(p.to_path_buf());
                break;
            }
        }
    }
    let image_path = image_path.filter(|p| p.is_file());
    if let Some(p) = &image_path {
        println!("using image background: {}", p.display());
    } else {
        println!("no image background found; using generated fallback");
    }
    let mut tr = TextRenderer::new();
    let styles = styles();
    build_sheet(
        &out_dir.join("sheet.png"),
        300,
        120,
        22.0,
        &[0, 1, 2, 3, 4, 5, 6],
        &styles,
        &mut tr,
        image_path.as_deref(),
    );
    build_sheet(
        &out_dir.join("zoom.png"),
        420,
        150,
        42.0,
        &[4, 6],
        &styles,
        &mut tr,
        image_path.as_deref(),
    );
    build_dot_sheet(
        &out_dir.join("dot.png"),
        300,
        120,
        22.0,
        &[0, 1, 2, 3, 4, 5, 6],
        &mut tr,
        image_path.as_deref(),
    );
    build_dot_sheet(
        &out_dir.join("dot-zoom.png"),
        420,
        150,
        42.0,
        &[4, 6],
        &mut tr,
        image_path.as_deref(),
    );
}

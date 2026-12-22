use crate::config::Rgba;
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    PixmapPaint, Point, Rect as SkRect, SpreadMode, Stroke, Transform,
};

pub const RENDER_SCALE: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }
}

pub struct Canvas {
    pub pixmap: Pixmap,
    pub scale: f32,
}

impl Canvas {
    pub fn new(logical_w: f32, logical_h: f32) -> Option<Self> {
        let pw = (logical_w * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let ph = (logical_h * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let pixmap = Pixmap::new(pw, ph)?;
        Some(Self {
            pixmap,
            scale: RENDER_SCALE as f32,
        })
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn clear(&mut self) {
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgba) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(rect) = SkRect::from_xywh(x, y, w, h) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        if let Some(path) = pb.finish() {
            self.fill_path(&path, color);
        }
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) {
        if let Some(path) = round_rect_path(x, y, w, h, r) {
            self.fill_path(&path, color);
        }
    }

    pub fn fill_round_rect_gradient(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        start: (f32, f32),
        end: (f32, f32),
        stops: &[(f32, Rgba)],
        opacity: f32,
    ) -> bool {
        let Some(path) = round_rect_path(x, y, w, h, r) else {
            return false;
        };
        if stops.len() < 2 || opacity <= 0.0 {
            return false;
        }
        let sk_stops: Vec<GradientStop> = stops
            .iter()
            .map(|(pos, color)| {
                GradientStop::new(
                    pos.clamp(0.0, 1.0),
                    Rgba {
                        a: color.a * opacity.clamp(0.0, 1.0),
                        ..*color
                    }
                    .to_color(),
                )
            })
            .collect();
        let Some(shader) = LinearGradient::new(
            Point::from_xy(start.0, start.1),
            Point::from_xy(end.0, end.1),
            sk_stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return false;
        };
        let mut paint = Paint::default();
        paint.shader = shader;
        paint.anti_alias = true;
        let transform = self.transform();
        self.pixmap
            .as_mut()
            .fill_path(&path, &paint, FillRule::Winding, transform, None);
        true
    }

    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        color: Rgba,
        width: f32,
    ) {
        if let Some(path) = round_rect_path(x, y, w, h, r) {
            self.stroke_path(&path, color, width);
        }
    }

    pub fn fill_polygon(&mut self, points: &[(f32, f32)], color: Rgba) {
        if points.len() < 3 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            pb.line_to(*x, *y);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            self.fill_path(&path, color);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: Rgba) {
        if r <= 0.0 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r);
        if let Some(path) = pb.finish() {
            self.fill_path(&path, color);
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, color: Rgba, width: f32) {
        if r <= 0.0 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r);
        if let Some(path) = pb.finish() {
            self.stroke_path(&path, color, width);
        }
    }

    pub fn fill_path(&mut self, path: &Path, color: Rgba) {
        let mut paint = Paint::default();
        paint.set_color(color.to_color());
        paint.anti_alias = true;
        let transform = self.transform();
        self.pixmap.as_mut().fill_path(
            path,
            &paint,
            FillRule::Winding,
            transform,
            None,
        );
    }

    pub fn stroke_path(&mut self, path: &Path, color: Rgba, width: f32) {
        if width <= 0.0 {
            return;
        }
        let mut paint = Paint::default();
        paint.set_color(color.to_color());
        paint.anti_alias = true;
        let mut stroke = Stroke::default();
        stroke.width = width;
        stroke.line_cap = LineCap::Round;
        stroke.line_join = LineJoin::Round;
        let transform = self.transform();
        self.pixmap.as_mut().stroke_path(
            path,
            &paint,
            &stroke,
            transform,
            None,
        );
    }

    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Rgba, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            self.stroke_path(&path, color, width);
        }
    }

    /// Draw a pixmap that is already sized in physical pixels at a logical position.
    pub fn draw_pixmap_px(&mut self, x_px: i32, y_px: i32, src: &Pixmap, opacity: f32) {
        if opacity <= 0.0 {
            return;
        }
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: tiny_skia::FilterQuality::Nearest,
        };
        self.pixmap.as_mut().draw_pixmap(
            x_px,
            y_px,
            src.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
    }

    /// Draw pixels directly into the pixmap using premultiplied RGBA bytes.
    pub fn blend_pixel_premult(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8) {
        let w = self.pixmap.width() as i32;
        let h = self.pixmap.height() as i32;
        if x < 0 || y < 0 || x >= w || y >= h || a == 0 {
            return;
        }
        let pw = self.pixmap.width();
        let data = self.pixmap.data_mut();
        let idx = ((y as u32 * pw + x as u32) * 4) as usize;
        let sa = a as f32 / 255.0;
        let inv = 1.0 - sa;
        let sr = r as f32 * sa;
        let sg = g as f32 * sa;
        let sb = b as f32 * sa;
        let dr = data[idx] as f32;
        let dg = data[idx + 1] as f32;
        let db = data[idx + 2] as f32;
        let da = data[idx + 3] as f32;
        let oa = sa + (da / 255.0) * inv;
        data[idx] = (sr + dr * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 1] = (sg + dg * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 2] = (sb + db * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    /// Draw premultiplied RGBA pixels at physical position, with a coverage multiplier.
    pub fn blend_mask_pixel(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8, coverage: u8) {
        if coverage == 0 {
            return;
        }
        let a2 = ((a as u32 * coverage as u32 + 127) / 255) as u8;
        if a2 == 0 {
            return;
        }
        let w = self.pixmap.width() as i32;
        let h = self.pixmap.height() as i32;
        if x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let pw = self.pixmap.width();
        let data = self.pixmap.data_mut();
        let idx = ((y as u32 * pw + x as u32) * 4) as usize;
        let sa = a2 as f32 / 255.0;
        let inv = 1.0 - sa;
        let sr = (r as f32 / 255.0) * sa * 255.0;
        let sg = (g as f32 / 255.0) * sa * 255.0;
        let sb = (b as f32 / 255.0) * sa * 255.0;
        let dr = data[idx] as f32;
        let dg = data[idx + 1] as f32;
        let db = data[idx + 2] as f32;
        let da = data[idx + 3] as f32;
        let oa = sa + (da / 255.0) * inv;
        data[idx] = (sr + dr * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 1] = (sg + dg * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 2] = (sb + db * inv).round().clamp(0.0, 255.0) as u8;
        data[idx + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    /// Convert the premultiplied RGBA pixmap to wl_shm ARGB8888 (little-endian BGRA).
    pub fn to_argb8888(&self, out: &mut Vec<u8>) {
        let data = self.pixmap.data();
        out.clear();
        out.reserve(data.len());
        for px in data.chunks_exact(4) {
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
    }
}

pub fn round_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    if r <= 0.001 {
        let rect = SkRect::from_xywh(x, y, w, h)?;
        pb.push_rect(rect);
        return pb.finish();
    }
    let k = 0.55228475 * r;
    let x0 = x;
    let y0 = y;
    let x1 = x + w;
    let y1 = y + h;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

/// Convert a straight-alpha RGBA image to a premultiplied tiny-skia Pixmap.
pub fn rgba_image_to_pixmap(img: &image::RgbaImage) -> Option<Pixmap> {
    let (w, h) = img.dimensions();
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for px in img.pixels() {
        let a = px[3] as u32;
        let pr = ((px[0] as u32 * a + 127) / 255) as u8;
        let pg = ((px[1] as u32 * a + 127) / 255) as u8;
        let pb = ((px[2] as u32 * a + 127) / 255) as u8;
        data.extend_from_slice(&[pr, pg, pb, px[3]]);
    }
    let size = tiny_skia::IntSize::from_wh(w, h)?;
    Pixmap::from_vec(data, size)
}

/// Draw a premultiplied RGBA PNG/JPEG decoded through `image` into a Pixmap.
pub fn decode_image_to_pixmap(bytes: &[u8], target_px: Option<u32>) -> Option<Pixmap> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = match target_px {
        Some(px) if px > 0 => {
            if img.width() == px && img.height() == px {
                img.to_rgba8()
            } else {
                img.resize_exact(px, px, image::imageops::FilterType::Lanczos3)
                    .to_rgba8()
            }
        }
        _ => img.to_rgba8(),
    };
    rgba_image_to_pixmap(&rgba)
}


use crate::config::Rgba;
use crate::render::{Canvas, RENDER_SCALE};
use cosmic_text::{
    Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    SwashCache, Weight,
};

pub const WEIGHT_NORMAL: u16 = 400;
pub const WEIGHT_MEDIUM: u16 = 500;
pub const WEIGHT_SEMIBOLD: u16 = 600;
pub const WEIGHT_BOLD: u16 = 700;

pub struct TextEngine {
    font_system: FontSystem,
    cache: SwashCache,
    pub scale: f32,
}

impl TextEngine {
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        // cosmic-text defaults generic sans-serif to "Open Sans". On many NixOS
        // systems that font is absent, so pick an installed family as fallback.
        let preferred = [
            "Sarasa UI J",
            "Sarasa Gothic SC",
            "Noto Sans CJK SC",
            "Noto Sans",
            "DejaVu Sans",
            "Liberation Sans",
            "Fira Sans",
        ];
        let mut chosen: Option<String> = None;
        {
            let db = font_system.db();
            'outer: for pref in preferred {
                for face in db.faces() {
                    for (family, _) in &face.families {
                        if family.eq_ignore_ascii_case(pref) {
                            chosen = Some(family.clone());
                            break 'outer;
                        }
                    }
                }
            }
        }
        if let Some(family) = chosen {
            font_system.db_mut().set_sans_serif_family(family);
        }
        Self {
            font_system,
            cache: SwashCache::new(),
            scale: RENDER_SCALE as f32,
        }
    }

    fn family<'a>(family: &'a str) -> Family<'a> {
        match family.to_ascii_lowercase().as_str() {
            "" | "sans" | "sans-serif" => Family::SansSerif,
            "serif" => Family::Serif,
            "monospace" | "mono" => Family::Monospace,
            "cursive" => Family::Cursive,
            "fantasy" => Family::Fantasy,
            _ => Family::Name(family),
        }
    }

    pub fn measure(
        &mut self,
        text: &str,
        size: f32,
        weight: u16,
        family: &str,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let px_size = (size * self.scale).max(1.0);
        let line_height = (px_size * 1.30).max(1.0);
        let metrics = Metrics::new(px_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let attrs = Attrs::new()
            .family(Self::family(family))
            .weight(Weight(weight));
        let mut buffer = buffer.borrow_with(&mut self.font_system);
        if let Some(w) = max_width {
            buffer.set_size(Some((w * self.scale).max(0.0)), None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        } else {
            buffer.set_size(None, None);
        }
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        let mut max_w = 0.0f32;
        let mut total_h = 0.0f32;
        for run in buffer.layout_runs() {
            max_w = max_w.max(run.line_w);
            total_h = total_h.max(run.line_top + run.line_height);
            if max_width.is_none() && run.line_top > 0.0 {
                break;
            }
        }
        if total_h <= 0.0 {
            total_h = line_height;
        }
        (max_w / self.scale, total_h / self.scale)
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        family: &str,
        color: Rgba,
        max_width: Option<f32>,
    ) {
        if text.is_empty() || color.a <= 0.0 {
            return;
        }
        let px_size = (size * self.scale).max(1.0);
        let line_height = (px_size * 1.30).max(1.0);
        let metrics = Metrics::new(px_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let attrs = Attrs::new()
            .family(Self::family(family))
            .weight(Weight(weight));
        if let Some(w) = max_width {
            buffer.set_size(Some((w * self.scale).max(0.0)), None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        } else {
            buffer.set_size(None, None);
        }
        buffer.set_text(text, &attrs, Shaping::Advanced, None);

        let base = Color::rgba(
            (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        let dest_x = (x * self.scale).round() as i32;
        let dest_y = (y * self.scale).round() as i32;
        let mut glyphs: Vec<(i32, i32, u8, u8, u8, u8)> = Vec::new();
        let cache = &mut self.cache;
        let font_system = &mut self.font_system;
        buffer.draw(font_system, cache, base, |gx, gy, _gw, _gh, c| {
            let (r, g, b, a) = c.as_rgba_tuple();
            if a > 0 {
                glyphs.push((dest_x + gx, dest_y + gy, r, g, b, a));
            }
        });
        for (gx, gy, r, g, b, a) in glyphs {
            canvas.blend_pixel_premult(gx, gy, r, g, b, a);
        }
    }

    /// Draw a single line with ellipsis clipped to `max_width`, returning its logical height.
    pub fn draw_clipped(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        family: &str,
        color: Rgba,
        max_width: f32,
    ) -> f32 {
        self.draw(canvas, text, x, y, size, weight, family, color, Some(max_width));
        self.measure(text, size, weight, family, Some(max_width)).1
    }
}

use crate::spec::Fit;
use crate::theme::{ResolvedSkin, Theme};
use image::imageops::{self, FilterType};
use image::RgbaImage;
use meta_gfx::render::{rgba_image_to_pixmap, round_rect_path, Canvas};
use meta_gfx::Rect;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tiny_skia::{FillRule, FilterQuality, Mask, Pixmap, PixmapPaint, Transform};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct SliceKey {
    path: PathBuf,
    x1: u32,
    x2: u32,
    y1: u32,
    y2: u32,
    scale_milli: u32,
}

struct SkinSlices {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    parts: [Option<Pixmap>; 9],
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct ImageKey {
    path: PathBuf,
    w: u32,
    h: u32,
    fit: u8,
}

const IMAGE_BYTES_BUDGET: usize = 12 * 1024 * 1024;
const IMAGE_MAX_ENTRIES: usize = 32;
const PIXMAP_BYTES_BUDGET: usize = 8 * 1024 * 1024;
const PIXMAP_MAX_ENTRIES: usize = 64;

struct CachedImage {
    image: Option<Arc<RgbaImage>>,
    bytes: usize,
    tick: u64,
}

struct CachedPixmap {
    pix: Option<Pixmap>,
    bytes: usize,
    tick: u64,
}

pub struct AssetStore {
    images: HashMap<PathBuf, CachedImage>,
    slices: HashMap<SliceKey, Option<SkinSlices>>,
    image_cache: HashMap<ImageKey, CachedPixmap>,
    image_tick: u64,
    image_bytes: usize,
    pixmap_tick: u64,
    pixmap_bytes: usize,
}

impl Default for AssetStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetStore {
    pub fn new() -> Self {
        Self {
            images: HashMap::new(),
            slices: HashMap::new(),
            image_cache: HashMap::new(),
            image_tick: 0,
            image_bytes: 0,
            pixmap_tick: 0,
            pixmap_bytes: 0,
        }
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.slices.clear();
        self.image_cache.clear();
        self.image_tick = 0;
        self.image_bytes = 0;
        self.pixmap_tick = 0;
        self.pixmap_bytes = 0;
    }

    fn evict_images(&mut self, keep: &PathBuf) {
        while self.images.len() > 1
            && (self.image_bytes > IMAGE_BYTES_BUDGET || self.images.len() > IMAGE_MAX_ENTRIES)
        {
            let victim = self
                .images
                .iter()
                .filter(|(path, _)| *path != keep)
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(path, _)| path.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(removed) = self.images.remove(&victim) {
                self.image_bytes = self.image_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn evict_pixmaps(&mut self, keep: &ImageKey) {
        while self.image_cache.len() > 1
            && (self.pixmap_bytes > PIXMAP_BYTES_BUDGET
                || self.image_cache.len() > PIXMAP_MAX_ENTRIES)
        {
            let victim = self
                .image_cache
                .iter()
                .filter(|(key, _)| *key != keep)
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(key, _)| key.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(removed) = self.image_cache.remove(&victim) {
                self.pixmap_bytes = self.pixmap_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn load_image(&mut self, theme: &Theme, src: &str) -> Option<Arc<RgbaImage>> {
        let path = theme.resolve_asset(src);
        if let Some(entry) = self.images.get_mut(&path) {
            self.image_tick += 1;
            entry.tick = self.image_tick;
            return entry.image.clone();
        }
        let rgba = fs::read(&path)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| Arc::new(img.to_rgba8()));
        let bytes = rgba.as_ref().map(|img| img.as_raw().len()).unwrap_or(0);
        self.image_tick += 1;
        self.images.insert(
            path.clone(),
            CachedImage {
                image: rgba.clone(),
                bytes,
                tick: self.image_tick,
            },
        );
        self.image_bytes += bytes;
        self.evict_images(&path);
        rgba
    }

    /// Natural size of an image in logical pixels (1 image pixel = 1 logical px).
    pub fn image_size(&mut self, theme: &Theme, src: &str) -> Option<(f32, f32)> {
        let img = self.load_image(theme, src)?;
        Some((img.width() as f32, img.height() as f32))
    }

    /// Draw a nine-slice skin into the body `rect`, expanded by the skin's
    /// `outsets`. Returns false if the skin has no image or the image failed
    /// to load, allowing the caller to fall back to procedural styling.
    pub fn draw_skin(
        &mut self,
        canvas: &mut Canvas,
        theme: &Theme,
        rect: Rect,
        resolved: ResolvedSkin<'_>,
        alpha: f32,
        origin: (f32, f32),
    ) -> bool {
        let Some(image_path) = resolved.image else {
            return false;
        };
        let Some(rgba) = self.load_image(theme, image_path) else {
            return false;
        };
        let skin = resolved.skin;
        let scale = if skin.scale > 0.0 { skin.scale } else { 1.0 };
        let w = rgba.width();
        let h = rgba.height();
        if w == 0 || h == 0 {
            return false;
        }

        let to_px_x = |v: f32| ((v.max(0.0) * scale).round() as u32).min(w);
        let to_px_y = |v: f32| ((v.max(0.0) * scale).round() as u32).min(h);
        let l = to_px_x(skin.slice.left);
        let r = to_px_x(skin.slice.right);
        let t = to_px_y(skin.slice.top);
        let b = to_px_y(skin.slice.bottom);
        let x1 = l.min(w);
        let x2 = w.saturating_sub(r).max(x1);
        let y1 = t.min(h);
        let y2 = h.saturating_sub(b).max(y1);
        let key = SliceKey {
            path: theme.resolve_asset(image_path),
            x1,
            x2,
            y1,
            y2,
            scale_milli: (scale * 1000.0).round().max(1.0) as u32,
        };
        if !self.slices.contains_key(&key) {
            let slices = build_slices(&rgba, x1, x2, y1, y2, scale);
            self.slices.insert(key.clone(), slices);
            if self.slices.len() > 96 {
                // Keep cache bounded during theme/state churn.
                self.slices.retain(|k, _| k == &key);
            }
        }
        let Some(Some(slices)) = self.slices.get(&key) else {
            return false;
        };

        let visual = Rect::new(
            rect.x - skin.outsets.left,
            rect.y - skin.outsets.top,
            (rect.w + skin.outsets.left + skin.outsets.right).max(0.0),
            (rect.h + skin.outsets.top + skin.outsets.bottom).max(0.0),
        );
        if visual.w <= 0.0 || visual.h <= 0.0 {
            return true;
        }

        let (dl, dr) = clamp_sides(slices.left, slices.right, visual.w);
        let (dt, db) = clamp_sides(slices.top, slices.bottom, visual.h);
        let dw = (visual.w - dl - dr).max(0.0);
        let dh = (visual.h - dt - db).max(0.0);

        let x = [visual.x, visual.x + dl, visual.x + visual.w - dr];
        let y = [visual.y, visual.y + dt, visual.y + visual.h - db];
        let ws = [dl, dw, dr];
        let hs = [dt, dh, db];
        let opacity = (alpha * resolved.opacity).clamp(0.0, 1.0);

        for row in 0..3 {
            for col in 0..3 {
                if ws[col] <= 0.0 || hs[row] <= 0.0 {
                    continue;
                }
                if let Some(part) = slices.parts[row * 3 + col].as_ref() {
                    draw_slice(
                        canvas,
                        part,
                        Rect::new(x[col], y[row], ws[col], hs[row]),
                        origin,
                        opacity,
                    );
                }
            }
        }
        true
    }

    /// Draw a normal image (not nine-sliced) into `rect`.
    pub fn draw_image(
        &mut self,
        canvas: &mut Canvas,
        theme: &Theme,
        src: &str,
        rect: Rect,
        origin: (f32, f32),
        fit: Fit,
        opacity: f32,
        radius: f32,
    ) -> bool {
        if rect.w <= 0.0 || rect.h <= 0.0 || opacity <= 0.0 {
            return false;
        }
        let target_w = ((rect.w * canvas.scale).round() as u32).max(1);
        let target_h = ((rect.h * canvas.scale).round() as u32).max(1);
        let path = theme.resolve_asset(src);
        let fit_id = match fit {
            Fit::Contain => 0,
            Fit::Cover => 1,
            Fit::Stretch => 2,
        };
        let key = ImageKey {
            path: path.clone(),
            w: target_w,
            h: target_h,
            fit: fit_id,
        };
        if !self.image_cache.contains_key(&key) {
            let pix = self
                .load_image(theme, src)
                .and_then(|rgba| render_image(&rgba, target_w, target_h, fit))
                .and_then(|rgba| rgba_image_to_pixmap(&rgba));
            let bytes = pix.as_ref().map(|p| p.data().len()).unwrap_or(0);
            self.pixmap_tick += 1;
            self.image_cache.insert(
                key.clone(),
                CachedPixmap {
                    pix,
                    bytes,
                    tick: self.pixmap_tick,
                },
            );
            self.pixmap_bytes += bytes;
            self.evict_pixmaps(&key);
        } else if let Some(entry) = self.image_cache.get_mut(&key) {
            self.pixmap_tick += 1;
            entry.tick = self.pixmap_tick;
        }
        let Some(CachedPixmap { pix: Some(pix), .. }) = self.image_cache.get(&key) else {
            return false;
        };
        let px = ((origin.0 + rect.x) * canvas.scale).round() as i32;
        let py = ((origin.1 + rect.y) * canvas.scale).round() as i32;
        let opacity = opacity.clamp(0.0, 1.0);
        if radius > 0.0 {
            let x0 = (origin.0 + rect.x) * canvas.scale;
            let y0 = (origin.1 + rect.y) * canvas.scale;
            let r = radius * canvas.scale;
            if let Some(path) = round_rect_path(
                x0,
                y0,
                pix.width() as f32,
                pix.height() as f32,
                r,
            ) {
                if let Some(mut mask) = Mask::new(canvas.pixmap.width(), canvas.pixmap.height()) {
                    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                    let paint = PixmapPaint {
                        opacity,
                        blend_mode: tiny_skia::BlendMode::SourceOver,
                        quality: FilterQuality::Bilinear,
                    };
                    canvas.pixmap.as_mut().draw_pixmap(
                        px,
                        py,
                        pix.as_ref(),
                        &paint,
                        Transform::identity(),
                        Some(&mask),
                    );
                    return true;
                }
            }
        }
        canvas.draw_pixmap_px(px, py, pix, opacity);
        true
    }
}

fn clamp_sides(a: f32, b: f32, total: f32) -> (f32, f32) {
    let a = a.max(0.0);
    let b = b.max(0.0);
    let sum = a + b;
    if sum <= total || sum <= 0.0 {
        (a, b)
    } else {
        let k = total / sum;
        (a * k, b * k)
    }
}

fn build_slices(
    rgba: &RgbaImage,
    x1: u32,
    x2: u32,
    y1: u32,
    y2: u32,
    scale: f32,
) -> Option<SkinSlices> {
    let w = rgba.width();
    let h = rgba.height();
    let xs = [0, x1, x2, w];
    let ys = [0, y1, y2, h];
    let mut parts: [Option<Pixmap>; 9] = std::array::from_fn(|_| None);
    for row in 0..3 {
        for col in 0..3 {
            let x0 = xs[col];
            let x3 = xs[col + 1];
            let y0 = ys[row];
            let y3 = ys[row + 1];
            if x3 <= x0 || y3 <= y0 {
                continue;
            }
            let crop = imageops::crop_imm(rgba, x0, y0, x3 - x0, y3 - y0).to_image();
            parts[row * 3 + col] = rgba_image_to_pixmap(&crop);
        }
    }
    Some(SkinSlices {
        left: x1 as f32 / scale,
        right: (w - x2) as f32 / scale,
        top: y1 as f32 / scale,
        bottom: (h - y2) as f32 / scale,
        parts,
    })
}

fn draw_slice(
    canvas: &mut Canvas,
    src: &Pixmap,
    dest: Rect,
    origin: (f32, f32),
    opacity: f32,
) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    if sw <= 0.0 || sh <= 0.0 {
        return;
    }
    let dx = (origin.0 + dest.x) * canvas.scale;
    let dy = (origin.1 + dest.y) * canvas.scale;
    let dw = dest.w * canvas.scale;
    let dh = dest.h * canvas.scale;
    if dw <= 0.0 || dh <= 0.0 {
        return;
    }
    let sx = dw / sw;
    let sy = dh / sh;
    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: tiny_skia::BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    let transform = Transform::from_row(sx, 0.0, 0.0, sy, dx, dy);
    canvas.pixmap.as_mut().draw_pixmap(
        0,
        0,
        src.as_ref(),
        &paint,
        transform,
        None,
    );
}

fn render_image(src: &RgbaImage, tw: u32, th: u32, fit: Fit) -> Option<RgbaImage> {
    if tw == 0 || th == 0 || src.width() == 0 || src.height() == 0 {
        return None;
    }
    match fit {
        Fit::Stretch => Some(imageops::resize(src, tw, th, FilterType::Lanczos3)),
        Fit::Contain => {
            let k = (tw as f32 / src.width() as f32).min(th as f32 / src.height() as f32);
            let fw = ((src.width() as f32 * k).round() as u32).clamp(1, tw);
            let fh = ((src.height() as f32 * k).round() as u32).clamp(1, th);
            let resized = imageops::resize(src, fw, fh, FilterType::Lanczos3);
            let mut out = RgbaImage::new(tw, th);
            imageops::overlay(&mut out, &resized, ((tw - fw) / 2) as i64, ((th - fh) / 2) as i64);
            Some(out)
        }
        Fit::Cover => {
            let k = (tw as f32 / src.width() as f32).max(th as f32 / src.height() as f32);
            let rw = ((src.width() as f32 * k).round() as u32).max(tw);
            let rh = ((src.height() as f32 * k).round() as u32).max(th);
            let resized = imageops::resize(src, rw, rh, FilterType::Lanczos3);
            let x = (rw - tw) / 2;
            let y = (rh - th) / 2;
            Some(imageops::crop_imm(&resized, x, y, tw, th).to_image())
        }
    }
}

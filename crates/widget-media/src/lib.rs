mod cava;
mod mpris;

use crate::cava::CavaProcess;
use crate::mpris::{MediaInfo, MediaMonitor, MediaShared, PlaybackStatus};
use osd_core::config::{
    parse_color, val_bool, val_f32, val_i64, val_str, OsdConfig, Rgba,
};
use osd_core::render::{Canvas, Rect, Size, RENDER_SCALE};
use osd_core::{
    parse_click_action, ClickAction, DrawEnv, MeasureEnv, Widget, WidgetAction, WEIGHT_MEDIUM,
    WEIGHT_NORMAL, WEIGHT_SEMIBOLD,
};
use serde_json::Value;
use std::f32::consts::PI;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoMediaMode {
    Clock,
    Placeholder,
    Hide,
}

#[derive(Clone)]
struct VisualizerConfig {
    enabled: bool,
    bars: usize,
    width: f32,
    height: f32,
    gap: f32,
    color: Option<Rgba>,
    show_when_paused: bool,
    cava_path: String,
    framerate: u32,
    sensitivity: f32,
    input_method: String,
    input_source: String,
}

impl Default for VisualizerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bars: 12,
            width: 48.0,
            height: 36.0,
            gap: 2.0,
            color: None,
            show_when_paused: true,
            cava_path: "cava".into(),
            framerate: 30,
            sensitivity: 100.0,
            input_method: "pipewire".into(),
            input_source: "auto".into(),
        }
    }
}

#[derive(Clone)]
struct CoverGradientConfig {
    enabled: bool,
    angle: f32,
    mix: f32,
    opacity: f32,
}

impl Default for CoverGradientConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            angle: 135.0,
            mix: 0.42,
            opacity: 0.92,
        }
    }
}

#[derive(Clone)]
struct MediaConfig {
    width: f32,
    padding_x: f32,
    padding_y: f32,
    gap: f32,
    clock_size: f32,
    cover_radius: f32,
    row_gap: f32,
    show_clock: bool,
    show_cover: bool,
    show_title: bool,
    show_artist: bool,
    show_album: bool,
    show_progress: bool,
    show_status: bool,
    show_when_no_media: bool,
    no_media_mode: NoMediaMode,
    placeholder_title: String,
    placeholder_artist: String,
    title_font_size: f32,
    artist_font_size: f32,
    album_font_size: f32,
    title_color: Option<Rgba>,
    artist_color: Option<Rgba>,
    album_color: Option<Rgba>,
    progress_height: f32,
    progress_color: Option<Rgba>,
    clock_ticks: bool,
    clock_hands: bool,
    clock_second_hand: bool,
    clock_face_color: Option<Rgba>,
    clock_hand_color: Option<Rgba>,
    clock_second_color: Option<Rgba>,
    clock_tick_color: Option<Rgba>,
    cover_overlay: Option<Rgba>,
    gradient: CoverGradientConfig,
    visualizer: VisualizerConfig,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            width: 270.0,
            padding_x: 10.0,
            padding_y: 8.0,
            gap: 10.0,
            clock_size: 48.0,
            cover_radius: 10.0,
            row_gap: 4.0,
            show_clock: true,
            show_cover: true,
            show_title: true,
            show_artist: true,
            show_album: false,
            show_progress: true,
            show_status: true,
            show_when_no_media: true,
            no_media_mode: NoMediaMode::Clock,
            placeholder_title: String::new(),
            placeholder_artist: String::new(),
            title_font_size: 13.5,
            artist_font_size: 11.5,
            album_font_size: 10.5,
            title_color: None,
            artist_color: None,
            album_color: None,
            progress_height: 3.0,
            progress_color: None,
            clock_ticks: true,
            clock_hands: true,
            clock_second_hand: true,
            clock_face_color: None,
            clock_hand_color: None,
            clock_second_color: None,
            clock_tick_color: None,
            cover_overlay: None,
            gradient: CoverGradientConfig::default(),
            visualizer: VisualizerConfig::default(),
        }
    }
}

#[derive(Default)]
struct CoverCache {
    url: String,
    source: Option<image::RgbaImage>,
    palette: Option<[Rgba; 2]>,
    failed: bool,
    rounded: Option<(u32, u32, Pixmap)>,
}

impl CoverCache {
    fn sync_url(&mut self, url: &str) {
        if self.url == url {
            return;
        }
        self.url = url.to_string();
        self.source = None;
        self.palette = None;
        self.failed = false;
        self.rounded = None;
        let Some(path) = art_url_to_path(url) else {
            self.failed = true;
            return;
        };
        match fs::read(&path)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
        {
            Some(img) => {
                let rgba = img.to_rgba8();
                self.palette = extract_palette(&rgba);
                self.source = Some(rgba);
            }
            None => self.failed = true,
        }
    }

    fn palette(&self) -> Option<[Rgba; 2]> {
        self.palette
    }

    fn rounded(&mut self, px: u32, radius_px: u32) -> Option<&Pixmap> {
        let need = match &self.rounded {
            Some((p, r, _)) if *p == px && *r == radius_px => {
                return self.rounded.as_ref().map(|(_, _, pix)| pix)
            }
            _ => true,
        };
        if need {
            self.rounded = None;
            if let Some(src) = &self.source {
                if let Some(pix) = make_rounded_cover(src, px, radius_px) {
                    self.rounded = Some((px, radius_px, pix));
                }
            }
        }
        self.rounded.as_ref().map(|(_, _, pix)| pix)
    }
}

#[derive(Clone, Copy)]
struct OverlayGeom {
    clock: Option<(f32, f32, f32)>,
    progress: Option<(f32, f32, f32, f32)>,
    vis: Option<VisGeom>,
}

#[derive(Clone, Copy)]
struct VisGeom {
    x: f32,
    top: f32,
    h: f32,
    bars: usize,
    gap: f32,
    bar_w: f32,
    color: Rgba,
    show_bars: bool,
}

pub struct MediaWidget {
    cfg: MediaConfig,
    _monitor: Option<MediaMonitor>,
    shared: MediaShared,
    visible: bool,
    _last_version: u64,
    cava: Option<CavaProcess>,
    last_cava_frame: u64,
    last_cava_spawn: Option<Instant>,
    cava_error_logged: bool,
    last_ui_step: i64,
    overlay: Option<OverlayGeom>,
    cover: CoverCache,
    on_click: Option<ClickAction>,
    cover_rect: Option<Rect>,
}

impl MediaWidget {
    pub fn new() -> Self {
        cava::cleanup_stale_configs();
        let monitor = MediaMonitor::spawn();
        let shared = monitor.shared();
        Self {
            cfg: MediaConfig::default(),
            _monitor: Some(monitor),
            shared,
            visible: false,
            _last_version: u64::MAX,
            cava: None,
            last_cava_frame: 0,
            last_cava_spawn: None,
            cava_error_logged: false,
            last_ui_step: i64::MIN,
            overlay: None,
            cover: CoverCache::default(),
            on_click: None,
            cover_rect: None,
        }
    }

    fn parse_config(&self, v: &Value) -> MediaConfig {
        let mut c = MediaConfig::default();
        let clock = v.get("clock");
        let vis = v.get("visualizer");
        c.width = val_f32(Some(v), "width", c.width).clamp(60.0, 1200.0);
        c.padding_x = val_f32(Some(v), "padding_x", c.padding_x).clamp(0.0, 64.0);
        c.padding_y = val_f32(Some(v), "padding_y", c.padding_y).clamp(0.0, 64.0);
        c.gap = val_f32(Some(v), "gap", c.gap).clamp(0.0, 64.0);
        c.clock_size = val_f32(Some(v), "clock_size", c.clock_size).clamp(16.0, 256.0);
        c.cover_radius = val_f32(Some(v), "cover_radius", c.cover_radius).clamp(0.0, 128.0);
        c.row_gap = val_f32(Some(v), "row_gap", c.row_gap).clamp(0.0, 32.0);
        c.show_clock = val_bool(Some(v), "show_clock", c.show_clock);
        c.show_cover = val_bool(Some(v), "show_cover", c.show_cover);
        c.show_title = val_bool(Some(v), "show_title", c.show_title);
        c.show_artist = val_bool(Some(v), "show_artist", c.show_artist);
        c.show_album = val_bool(Some(v), "show_album", c.show_album);
        c.show_progress = val_bool(Some(v), "show_progress", c.show_progress);
        c.show_status = val_bool(Some(v), "show_status", c.show_status);
        c.show_when_no_media = val_bool(Some(v), "show_when_no_media", c.show_when_no_media);
        c.no_media_mode = match val_str(Some(v), "no_media_mode", "clock").as_str() {
            "hide" => NoMediaMode::Hide,
            "placeholder" => NoMediaMode::Placeholder,
            _ => NoMediaMode::Clock,
        };
        c.placeholder_title = val_str(Some(v), "placeholder_title", &c.placeholder_title);
        c.placeholder_artist = val_str(Some(v), "placeholder_artist", &c.placeholder_artist);
        c.title_font_size = val_f32(Some(v), "title_font_size", c.title_font_size).clamp(6.0, 48.0);
        c.artist_font_size =
            val_f32(Some(v), "artist_font_size", c.artist_font_size).clamp(6.0, 48.0);
        c.album_font_size =
            val_f32(Some(v), "album_font_size", c.album_font_size).clamp(6.0, 48.0);
        c.title_color = parse_opt_color(v, "title_color");
        c.artist_color = parse_opt_color(v, "artist_color");
        c.album_color = parse_opt_color(v, "album_color");
        c.progress_height = val_f32(Some(v), "progress_height", c.progress_height).clamp(1.0, 24.0);
        c.progress_color = parse_opt_color(v, "progress_color");
        c.clock_ticks = val_bool(clock, "show_ticks", val_bool(Some(v), "clock_ticks", c.clock_ticks));
        c.clock_hands = val_bool(clock, "show_hands", val_bool(Some(v), "clock_hands", c.clock_hands));
        c.clock_second_hand = val_bool(
            clock,
            "show_second_hand",
            val_bool(Some(v), "clock_second_hand", c.clock_second_hand),
        );
        c.clock_face_color = parse_opt_color_in(clock, "face_color")
            .or_else(|| parse_opt_color(v, "clock_face_color"));
        c.clock_hand_color = parse_opt_color_in(clock, "hand_color")
            .or_else(|| parse_opt_color(v, "clock_hand_color"));
        c.clock_second_color = parse_opt_color_in(clock, "second_color")
            .or_else(|| parse_opt_color(v, "clock_second_color"));
        c.clock_tick_color = parse_opt_color_in(clock, "tick_color")
            .or_else(|| parse_opt_color(v, "clock_tick_color"));
        c.cover_overlay = parse_opt_color_in(clock, "cover_overlay")
            .or_else(|| parse_opt_color(v, "cover_overlay"));

        let grad = v
            .get("cover_gradient")
            .or_else(|| v.get("gradient"));
        let mut gcfg = CoverGradientConfig::default();
        gcfg.enabled = val_bool(grad, "enabled", gcfg.enabled);
        gcfg.angle = val_f32(grad, "angle", gcfg.angle);
        gcfg.mix = val_f32(grad, "mix", gcfg.mix).clamp(0.0, 1.0);
        gcfg.opacity = val_f32(grad, "opacity", gcfg.opacity).clamp(0.0, 1.0);
        c.gradient = gcfg;

        let mut vis_cfg = VisualizerConfig::default();
        let vis_src = vis.or_else(|| Some(v));
        vis_cfg.enabled = val_bool(
            vis,
            "enabled",
            val_bool(Some(v), "show_visualizer", vis_cfg.enabled),
        );
        vis_cfg.bars = val_i64(vis_src, "bars", vis_cfg.bars as i64).clamp(1, 64) as usize;
        vis_cfg.width = val_f32(vis_src, "width", vis_cfg.width).clamp(4.0, 400.0);
        vis_cfg.height = val_f32(vis_src, "height", vis_cfg.height).clamp(2.0, 400.0);
        vis_cfg.gap = val_f32(vis_src, "gap", vis_cfg.gap).clamp(0.0, 32.0);
        vis_cfg.color = parse_opt_color_in(vis, "color")
            .or_else(|| parse_opt_color(v, "visualizer_color"));
        vis_cfg.show_when_paused =
            val_bool(vis, "show_when_paused", vis_cfg.show_when_paused);
        vis_cfg.cava_path = val_str(vis_src, "cava_path", &vis_cfg.cava_path);
        vis_cfg.framerate =
            val_i64(vis_src, "framerate", vis_cfg.framerate as i64).clamp(5, 120) as u32;
        vis_cfg.sensitivity =
            val_f32(vis_src, "sensitivity", vis_cfg.sensitivity).clamp(1.0, 1000.0);
        vis_cfg.input_method = val_str(vis_src, "input_method", &vis_cfg.input_method);
        vis_cfg.input_source = val_str(vis_src, "input_source", &vis_cfg.input_source);
        c.visualizer = vis_cfg;
        c
    }

    fn sync_cava(&mut self, info: &MediaInfo) {
        let want = self.visible && info.is_playing() && self.cfg.visualizer.enabled;
        if !want {
            if let Some(mut proc) = self.cava.take() {
                proc.stop();
            }
            self.last_cava_frame = 0;
            return;
        }
        if let Some(proc) = &mut self.cava {
            if !proc.is_alive() {
                self.cava = None;
            }
        }
        if self.cava.is_none() {
            if let Some(last) = self.last_cava_spawn {
                if last.elapsed() < Duration::from_secs(5) {
                    return;
                }
            }
            self.last_cava_spawn = Some(Instant::now());
            let v = &self.cfg.visualizer;
            match CavaProcess::spawn(
                &v.cava_path,
                v.bars,
                v.framerate,
                v.sensitivity,
                &v.input_method,
                &v.input_source,
            ) {
                Ok(proc) => {
                    self.cava = Some(proc);
                    self.last_cava_frame = 0;
                    self.last_cava_spawn = None;
                    self.cava_error_logged = false;
                }
                Err(e) => {
                    if !self.cava_error_logged {
                        eprintln!("cosmic-meta-osd: cava unavailable: {e}");
                        self.cava_error_logged = true;
                    }
                }
            }
        }
    }

    fn title_text<'a>(&'a self, info: &'a MediaInfo, has_media: bool) -> String {
        if has_media {
            info.title.clone()
        } else if self.cfg.show_title {
            self.cfg.placeholder_title.clone()
        } else {
            String::new()
        }
    }

    fn artist_text(&self, info: &MediaInfo, has_media: bool) -> String {
        if has_media {
            info.artists_text()
        } else if self.cfg.show_artist {
            self.cfg.placeholder_artist.clone()
        } else {
            String::new()
        }
    }

    fn album_text(&self, info: &MediaInfo, has_media: bool) -> String {
        if has_media {
            info.album.clone()
        } else {
            String::new()
        }
    }

    fn visualizer_reserved(&self, has_media: bool) -> bool {
        has_media && self.cfg.visualizer.enabled
    }

    fn text_column_enabled(&self, has_media: bool) -> bool {
        if has_media {
            self.cfg.show_title
                || self.cfg.show_artist
                || self.cfg.show_album
                || self.cfg.show_progress
                || self.cfg.show_status
        } else {
            (self.cfg.show_title && !self.cfg.placeholder_title.is_empty())
                || (self.cfg.show_artist && !self.cfg.placeholder_artist.is_empty())
        }
    }

    fn is_compact_clock(&self, has_media: bool, text_enabled: bool) -> bool {
        if text_enabled || self.visualizer_reserved(has_media) {
            return false;
        }
        if !has_media && self.cfg.no_media_mode != NoMediaMode::Clock {
            return false;
        }
        true
    }

    fn text_column_height(&self, cfg: &OsdConfig, info: &MediaInfo, has_media: bool) -> f32 {
        let title = self.title_text(info, has_media);
        let artist = self.artist_text(info, has_media);
        let album = self.album_text(info, has_media);
        let title_px = cfg.px(self.cfg.title_font_size);
        let artist_px = cfg.px(self.cfg.artist_font_size);
        let album_px = cfg.px(self.cfg.album_font_size);
        let status_size = cfg.px(9.0);
        let progress_h = cfg.px(self.cfg.progress_height);
        let row_gap = cfg.px(self.cfg.row_gap);
        let mut cur = RowCursor::new(row_gap);
        let mut text_rows = 0usize;
        if self.cfg.show_title && !title.is_empty() {
            cur.next(title_px * 1.30);
            text_rows += 1;
        }
        if self.cfg.show_artist && !artist.is_empty() {
            cur.next(artist_px * 1.30);
            text_rows += 1;
        }
        if self.cfg.show_album && !album.is_empty() {
            cur.next(album_px * 1.30);
            text_rows += 1;
        }
        if has_media && self.cfg.show_status && text_rows == 0 {
            cur.next(status_size * 1.2);
        }
        if has_media && self.cfg.show_progress {
            cur.next(progress_h);
        }
        cur.y
    }

    /// Compute capsule width, height, text column width and whether the text
    /// column is present. Lengths are logical pixels including padding.
    fn content_width(
        &self,
        cfg: &OsdConfig,
        has_media: bool,
        compact: bool,
        text_enabled: bool,
    ) -> (f32, f32, f32, bool) {
        let clock = cfg.px(self.cfg.clock_size);
        let pad_x = cfg.px(self.cfg.padding_x);
        let pad_y = cfg.px(self.cfg.padding_y);
        let gap = cfg.px(self.cfg.gap);
        let height = clock + 2.0 * pad_y;
        if compact {
            return (clock + 2.0 * pad_x, height, 0.0, false);
        }
        if !text_enabled {
            let mut width = clock + 2.0 * pad_x;
            if self.visualizer_reserved(has_media) {
                width += gap + cfg.px(self.cfg.visualizer.width);
            }
            return (width, height, 0.0, false);
        }
        let width = cfg.px(self.cfg.width).max(clock + 2.0 * pad_x);
        let mut text_w = width - 2.0 * pad_x - clock - gap;
        if self.visualizer_reserved(has_media) {
            let vis_w = cfg.px(self.cfg.visualizer.width);
            text_w -= gap + vis_w;
        }
        let text_w = text_w.max(1.0);
        (width, height, text_w, true)
    }

}

impl Default for MediaWidget {
    fn default() -> Self {
        Self::new()
    }
}

struct RowCursor {
    y: f32,
    started: bool,
    gap: f32,
}

impl RowCursor {
    fn new(gap: f32) -> Self {
        Self {
            y: 0.0,
            started: false,
            gap,
        }
    }
    fn next(&mut self, h: f32) -> f32 {
        if self.started {
            self.y += self.gap;
        }
        let y = self.y;
        self.y += h;
        self.started = true;
        y
    }
}

impl Widget for MediaWidget {
    fn name(&self) -> &'static str {
        "media"
    }

    fn configure(&mut self, cfg: &Value, _osd: &OsdConfig) {
        self.on_click = parse_click_action(cfg);
        let old = self.cfg.clone();
        let new_cfg = self.parse_config(cfg);
        let cava_changed = old.visualizer.bars != new_cfg.visualizer.bars
            || old.visualizer.enabled != new_cfg.visualizer.enabled
            || old.visualizer.cava_path != new_cfg.visualizer.cava_path
            || old.visualizer.framerate != new_cfg.visualizer.framerate
            || old.visualizer.sensitivity != new_cfg.visualizer.sensitivity
            || old.visualizer.input_method != new_cfg.visualizer.input_method
            || old.visualizer.input_source != new_cfg.visualizer.input_source;
        if cava_changed {
            if let Some(mut proc) = self.cava.take() {
                proc.stop();
            }
            self.last_cava_frame = 0;
        }
        self.cfg = new_cfg;
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let (info, _) = self.shared.snapshot();
        let has_media = info.has_media();
        if !has_media
            && (!self.cfg.show_when_no_media || self.cfg.no_media_mode == NoMediaMode::Hide)
        {
            return None;
        }
        let text_enabled = self.text_column_enabled(has_media);
        let compact = self.is_compact_clock(has_media, text_enabled);
        let (width, _, _, _) = self.content_width(env.cfg, has_media, compact, text_enabled);
        let pad_y = env.cfg.px(self.cfg.padding_y);
        if compact {
            let clock = env.cfg.px(self.cfg.clock_size);
            return Some(Size::new(width.ceil(), (clock + 2.0 * pad_y).ceil()));
        }
        let clock = env.cfg.px(self.cfg.clock_size);
        let text_h = if text_enabled {
            self.text_column_height(env.cfg, &info, has_media)
        } else {
            0.0
        };
        let content_h = clock.max(text_h);
        Some(Size::new(width.ceil(), (content_h + 2.0 * pad_y).ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let (info, _) = self.shared.snapshot();
        let has_media = info.has_media();
        if !has_media
            && (!self.cfg.show_when_no_media || self.cfg.no_media_mode == NoMediaMode::Hide)
        {
            self.cover_rect = None;
            return;
        }
        self.cover.sync_url(if has_media { &info.art_url } else { "" });
        self.overlay = None;
        let text_enabled = self.text_column_enabled(has_media);
        let compact = self.is_compact_clock(has_media, text_enabled);
        let cfg = env.cfg;
        let pad_x = cfg.px(self.cfg.padding_x);
        let gap = cfg.px(self.cfg.gap);
        let clock_d = cfg.px(self.cfg.clock_size);
        let pill_r = cfg.px(cfg.pill_radius);
        let border_w = cfg.px(cfg.border_width);

        canvas.fill_round_rect(rect.x, rect.y, rect.w, rect.h, pill_r, cfg.colors.pill);
        if has_media && self.cfg.gradient.enabled && !info.art_url.is_empty() {
            if let Some(pal) = self.cover.palette() {
                let base = cfg.colors.background;
                let mix = self.cfg.gradient.mix;
                let blend = |c: Rgba| Rgba {
                    r: c.r * (1.0 - mix) + base.r * mix,
                    g: c.g * (1.0 - mix) + base.g * mix,
                    b: c.b * (1.0 - mix) + base.b * mix,
                    a: 1.0,
                };
                let c0 = blend(pal[0]);
                let c1 = blend(pal[1]);
                let angle = self.cfg.gradient.angle.to_radians();
                let dx = angle.cos();
                let dy = angle.sin();
                let cx = rect.x + rect.w / 2.0;
                let cy = rect.y + rect.h / 2.0;
                let half = (dx.abs() * rect.w / 2.0 + dy.abs() * rect.h / 2.0).max(1.0);
                let stops = [(0.0f32, c0), (1.0f32, c1)];
                canvas.fill_round_rect_gradient(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    pill_r,
                    (cx - dx * half, cy - dy * half),
                    (cx + dx * half, cy + dy * half),
                    &stops,
                    self.cfg.gradient.opacity,
                );
            }
        }
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                pill_r,
                cfg.colors.pill_border,
                border_w,
            );
        }

        let text_h = self.text_column_height(cfg, &info, has_media);
        let content_h = clock_d.max(text_h);
        let content_top = rect.y + (rect.h - content_h) / 2.0;
        let text_top = content_top + (content_h - text_h) / 2.0;
        let content_left = rect.x + pad_x;
        let clock_cx = content_left + clock_d / 2.0;
        let clock_cy = rect.y + rect.h / 2.0;
        let clock_left = content_left;
        let clock_top = clock_cy - clock_d / 2.0;
        self.cover_rect = Some(Rect::new(clock_left, clock_top, clock_d, clock_d));

        // Rounded-rectangle cover or plain clock face.
        let cover_radius = cfg.px(self.cfg.cover_radius).min(clock_d / 2.0);
        let cover_radius_px = (cover_radius * RENDER_SCALE as f32).round() as u32;
        let cover_px = (clock_d * RENDER_SCALE as f32).round().max(8.0) as u32;
        let mut drew_cover = false;
        if has_media && self.cfg.show_cover && !info.art_url.is_empty() {
            if let Some(pix) = self.cover.rounded(cover_px, cover_radius_px) {
                let dx = (clock_left * RENDER_SCALE as f32).round() as i32;
                let dy = (clock_top * RENDER_SCALE as f32).round() as i32;
                canvas.draw_pixmap_px(dx, dy, pix, 1.0);
                drew_cover = true;
            }
        }
        if drew_cover {
            let overlay = self
                .cfg
                .cover_overlay
                .unwrap_or_else(|| Rgba::new(0.0, 0.0, 0.0, 0.28));
            canvas.fill_round_rect(
                clock_left,
                clock_top,
                clock_d,
                clock_d,
                cover_radius,
                overlay,
            );
        } else {
            let face = self.cfg.clock_face_color.unwrap_or_else(|| Rgba::new(1.0, 1.0, 1.0, 0.10));
            canvas.fill_round_rect(
                clock_left,
                clock_top,
                clock_d,
                clock_d,
                cover_radius,
                face,
            );
        }
        let ring_color = cfg.colors.border.with_alpha(cfg.colors.border.a.max(0.22));
        canvas.stroke_round_rect(
            clock_left + cfg.px(0.5),
            clock_top + cfg.px(0.5),
            (clock_d - cfg.px(1.0)).max(1.0),
            (clock_d - cfg.px(1.0)).max(1.0),
            (cover_radius - cfg.px(0.5)).max(0.0),
            ring_color,
            cfg.px(1.0),
        );
        let mut overlay = OverlayGeom {
            clock: None,
            progress: None,
            vis: None,
        };
        if self.cfg.show_clock {
            overlay.clock = Some((clock_cx, clock_cy, clock_d));
        }

        if compact {
            self.overlay = Some(overlay);
            return;
        }

        let text_x = content_left + clock_d + gap;
        let (_, _, text_w, _) = self.content_width(cfg, has_media, false, text_enabled);
        let title = self.title_text(&info, has_media);
        let artist = self.artist_text(&info, has_media);
        let album = self.album_text(&info, has_media);

        let title_px = cfg.px(self.cfg.title_font_size);
        let artist_px = cfg.px(self.cfg.artist_font_size);
        let album_px = cfg.px(self.cfg.album_font_size);
        let status_size = cfg.px(9.0);
        let progress_h = cfg.px(self.cfg.progress_height);
        let row_gap = cfg.px(self.cfg.row_gap);
        let title_color = self.cfg.title_color.unwrap_or(cfg.colors.text);
        let artist_color = self.cfg.artist_color.unwrap_or(Rgba {
            a: cfg.colors.text.a * 0.72,
            ..cfg.colors.text
        });
        let album_color = self.cfg.album_color.unwrap_or(Rgba {
            a: cfg.colors.text.a * 0.52,
            ..cfg.colors.text
        });
        let mut cursor = RowCursor::new(row_gap);
        cursor.y = text_top;
        let mut first_text_row: Option<(f32, f32)> = None;
        let mut text_rows = 0usize;
        let status_reserve = if has_media && self.cfg.show_status {
            status_size + cfg.px(3.0)
        } else {
            0.0
        };
        if self.cfg.show_title && !title.is_empty() {
            let rh = title_px * 1.30;
            let y = cursor.next(rh);
            if first_text_row.is_none() {
                first_text_row = Some((y, rh));
            }
            let avail = (text_w - status_reserve).max(1.0);
            env.text.draw(
                canvas,
                &title,
                text_x,
                y + (rh - title_px * 1.30) / 2.0,
                title_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                title_color,
                Some(avail),
            );
            text_rows += 1;
        }
        if self.cfg.show_artist && !artist.is_empty() {
            let rh = artist_px * 1.30;
            let y = cursor.next(rh);
            if first_text_row.is_none() {
                first_text_row = Some((y, rh));
            }
            env.text.draw(
                canvas,
                &artist,
                text_x,
                y,
                artist_px,
                WEIGHT_MEDIUM,
                &cfg.font_family,
                artist_color,
                Some(text_w),
            );
            text_rows += 1;
        }
        if self.cfg.show_album && !album.is_empty() {
            let rh = album_px * 1.30;
            let y = cursor.next(rh);
            if first_text_row.is_none() {
                first_text_row = Some((y, rh));
            }
            env.text.draw(
                canvas,
                &album,
                text_x,
                y,
                album_px,
                WEIGHT_NORMAL,
                &cfg.font_family,
                album_color,
                Some(text_w),
            );
            text_rows += 1;
        }
        if has_media && self.cfg.show_status && text_rows == 0 {
            let rh = status_size * 1.2;
            let y = cursor.next(rh);
            first_text_row = Some((y, rh));
        }
        if has_media && self.cfg.show_progress {
            let y = cursor.next(progress_h);
            let bar_bg = Rgba {
                a: 0.18,
                ..cfg.colors.text
            };
            canvas.fill_round_rect(text_x, y, text_w, progress_h, progress_h / 2.0, bar_bg);
            overlay.progress = Some((text_x, y, text_w, progress_h));
        }
        if has_media && self.cfg.show_status {
            let (ry, rh) = first_text_row.unwrap_or((text_top, status_size * 1.2));
            let sx = text_x + text_w - status_size;
            let sy = ry + (rh - status_size) / 2.0;
            let color = cfg.colors.text;
            match info.status {
                PlaybackStatus::Playing => {
                    let mut pb = tiny_skia::PathBuilder::new();
                    pb.move_to(sx + status_size * 0.18, sy);
                    pb.line_to(sx + status_size * 0.88, sy + status_size * 0.5);
                    pb.line_to(sx + status_size * 0.18, sy + status_size);
                    pb.close();
                    if let Some(path) = pb.finish() {
                        canvas.fill_path(&path, color);
                    }
                }
                PlaybackStatus::Paused => {
                    let bw = status_size * 0.28;
                    canvas.fill_round_rect(
                        sx + status_size * 0.10,
                        sy,
                        bw,
                        status_size,
                        bw * 0.3,
                        color,
                    );
                    canvas.fill_round_rect(
                        sx + status_size * 0.62,
                        sy,
                        bw,
                        status_size,
                        bw * 0.3,
                        color,
                    );
                }
                PlaybackStatus::Stopped => {
                    canvas.fill_round_rect(
                        sx + status_size * 0.12,
                        sy + status_size * 0.12,
                        status_size * 0.76,
                        status_size * 0.76,
                        status_size * 0.12,
                        color,
                    );
                }
            }
        }

        // Cava visualizer column geometry; bars are drawn in draw_overlay.
        if self.visualizer_reserved(has_media) {
            let v = &self.cfg.visualizer;
            let vis_w = cfg.px(v.width);
            let vis_h = cfg.px(v.height).min(clock_d);
            let vis_x = if text_enabled {
                text_x + text_w + gap
            } else {
                content_left + clock_d + gap
            };
            let vis_top = clock_cy - vis_h / 2.0;
            let bars = v.bars.max(1);
            let bar_gap = cfg.px(v.gap);
            let bar_w = ((vis_w - bar_gap * (bars.saturating_sub(1)) as f32) / bars as f32).max(1.0);
            let color = v.color.unwrap_or(cfg.colors.pill_active);
            let show_bars = info.is_playing() || v.show_when_paused;
            overlay.vis = Some(VisGeom {
                x: vis_x,
                top: vis_top,
                h: vis_h,
                bars,
                gap: bar_gap,
                bar_w,
                color,
                show_bars,
            });
        }
        self.overlay = Some(overlay);
    }

    fn draw_overlay(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, _rect: Rect) {
        let Some(overlay) = self.overlay else {
            return;
        };
        if let Some((cx, cy, d)) = overlay.clock {
            draw_clock_overlay(canvas, env.cfg, &self.cfg, cx, cy, d);
        }
        let (info, _) = self.shared.snapshot();
        if let Some((px, py, pw, ph)) = overlay.progress {
            let ratio = if info.length_us > 0 {
                let pos = info.current_position_us(Instant::now());
                (pos as f32 / info.length_us as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if ratio > 0.0 {
                let fill_color = self.cfg.progress_color.unwrap_or(env.cfg.colors.pill_active);
                let fw = (pw * ratio).max(ph.min(pw));
                canvas.fill_round_rect(px, py, fw, ph, ph / 2.0, fill_color);
            }
        }
        if let Some(vis) = overlay.vis {
            if !vis.show_bars {
                return;
            }
            let vals: Vec<f32> = self
                .cava
                .as_ref()
                .map(|c| c.latest().to_vec())
                .unwrap_or_default();
            for i in 0..vis.bars {
                let val = vals.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let bh = (vis.h * 0.08).max(vis.h * val);
                let bx = vis.x + i as f32 * (vis.bar_w + vis.gap);
                let by = vis.top + (vis.h - bh);
                canvas.fill_round_rect(bx, by, vis.bar_w, bh, vis.bar_w / 2.0, vis.color);
            }
        }
    }

    fn base_revision(&mut self) -> u64 {
        self.shared.snapshot().1
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.shared.set_visible(visible);
        if !visible {
            if let Some(mut proc) = self.cava.take() {
                proc.stop();
            }
            self.last_cava_frame = 0;
        }
    }

    fn tick(&mut self, _now_ms: i64) -> bool {
        let (info, version) = self.shared.snapshot();
        let mut changed = false;
        if version != self._last_version {
            self._last_version = version;
            changed = true;
        }
        let had_cava = self.cava.is_some();
        self.sync_cava(&info);
        if self.cava.is_some() != had_cava {
            changed = true;
        }
        if let Some(proc) = &mut self.cava {
            let _ = proc.poll();
            if proc.frame_seq() != self.last_cava_frame {
                self.last_cava_frame = proc.frame_seq();
                changed = true;
            }
            if !proc.is_alive() {
                self.cava = None;
                changed = true;
            }
        }
        if self.visible && (self.cfg.show_clock || self.cfg.show_progress) {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            let per_second = (self.cfg.show_progress && info.is_playing())
                || (self.cfg.show_clock
                    && self.cfg.clock_hands
                    && self.cfg.clock_second_hand);
            let per_minute = self.cfg.show_clock
                && self.cfg.clock_hands
                && !self.cfg.clock_second_hand;
            let step_ms = if per_second {
                1000
            } else if per_minute {
                60_000
            } else {
                0
            };
            if step_ms > 0 {
                let step = now / step_ms;
                if step != self.last_ui_step {
                    self.last_ui_step = step;
                    changed = true;
                }
            }
        }
        changed
    }

    fn animation_interval_ms(&self) -> Option<u32> {
        if !self.visible {
            return None;
        }
        if self.cava.is_some() {
            Some(50)
        } else {
            Some(250)
        }
    }

    fn click(&mut self, x: f32, y: f32) -> Option<WidgetAction> {
        let action = self.on_click.clone()?;
        let r = self.cover_rect?;
        if x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h {
            Some(WidgetAction::Click(action))
        } else {
            None
        }
    }

    fn handles_own_click(&self) -> bool {
        self.on_click.is_some()
    }
}

fn draw_clock_overlay(
    canvas: &mut Canvas,
    cfg: &OsdConfig,
    wcfg: &MediaConfig,
    cx: f32,
    cy: f32,
    d: f32,
) {
    let r = d / 2.0;
    let tick_color = wcfg
        .clock_tick_color
        .unwrap_or_else(|| Rgba::new(1.0, 1.0, 1.0, 0.78));
    if wcfg.clock_ticks {
        for i in 0..12 {
            let angle = i as f32 * PI / 6.0 - PI / 2.0;
            let major = i % 3 == 0;
            let r0 = r * if major { 0.74 } else { 0.81 };
            let r1 = r * 0.90;
            let x0 = cx + angle.cos() * r0;
            let y0 = cy + angle.sin() * r0;
            let x1 = cx + angle.cos() * r1;
            let y1 = cy + angle.sin() * r1;
            let width = (r * if major { 0.055 } else { 0.032 }).max(0.75);
            canvas.draw_line(x0, y0, x1, y1, tick_color, width);
        }
    }
    if !wcfg.clock_hands {
        return;
    }
    let (h, m, s) = local_time_parts();
    let hand_color = wcfg.clock_hand_color.unwrap_or(Rgba {
        a: 0.96,
        ..cfg.colors.text
    });
    let second_color = wcfg.clock_second_color.unwrap_or(cfg.colors.pill_active);
    let hour_ang = ((h % 12.0) + m / 60.0 + s / 3600.0) / 12.0 * 2.0 * PI - PI / 2.0;
    let min_ang = (m + s / 60.0) / 60.0 * 2.0 * PI - PI / 2.0;
    let hour_len = r * 0.48;
    let hour_tail = r * 0.12;
    canvas.draw_line(
        cx - hour_ang.cos() * hour_tail,
        cy - hour_ang.sin() * hour_tail,
        cx + hour_ang.cos() * hour_len,
        cy + hour_ang.sin() * hour_len,
        hand_color,
        (r * 0.11).max(1.4),
    );
    let min_len = r * 0.72;
    let min_tail = r * 0.14;
    canvas.draw_line(
        cx - min_ang.cos() * min_tail,
        cy - min_ang.sin() * min_tail,
        cx + min_ang.cos() * min_len,
        cy + min_ang.sin() * min_len,
        hand_color,
        (r * 0.075).max(1.1),
    );
    if wcfg.clock_second_hand {
        let sec_ang = s / 60.0 * 2.0 * PI - PI / 2.0;
        let sec_len = r * 0.82;
        let sec_tail = r * 0.18;
        canvas.draw_line(
            cx - sec_ang.cos() * sec_tail,
            cy - sec_ang.sin() * sec_tail,
            cx + sec_ang.cos() * sec_len,
            cy + sec_ang.sin() * sec_len,
            second_color,
            (r * 0.032).max(0.8),
        );
    }
    canvas.fill_circle(cx, cy, (r * 0.07).max(1.2), hand_color);
    if wcfg.clock_second_hand {
        canvas.fill_circle(cx, cy, (r * 0.035).max(0.7), second_color);
    }
}

fn local_time_parts() -> (f32, f32, f32) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if !ok {
        return (0.0, 0.0, 0.0);
    }
    let h = tm.tm_hour as f32;
    let m = tm.tm_min as f32;
    let s = tm.tm_sec as f32;
    (h, m, s)
}

fn parse_opt_color(v: &Value, key: &str) -> Option<Rgba> {
    v.get(key).and_then(|x| x.as_str()).and_then(parse_color)
}

fn parse_opt_color_in(v: Option<&Value>, key: &str) -> Option<Rgba> {
    v.and_then(|v| v.get(key))
        .and_then(|x| x.as_str())
        .and_then(parse_color)
}

fn art_url_to_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest);
    let path = String::from_utf8(decoded).ok()?;
    if path.is_empty() {
        return None;
    }
    Some(PathBuf::from(path))
}

fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = hex_val(bytes[i + 1]);
            let l = hex_val(bytes[i + 2]);
            if let (Some(h), Some(l)) = (h, l) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn make_rounded_cover(src: &image::RgbaImage, px: u32, radius_px: u32) -> Option<Pixmap> {
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 || px == 0 {
        return None;
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(src, x0, y0, side, side).to_image();
    let mut resized = image::imageops::resize(
        &cropped,
        px,
        px,
        image::imageops::FilterType::Lanczos3,
    );
    let c = px as f32 / 2.0;
    let r = (radius_px as f32).clamp(0.0, c);
    let inner = (c - r).max(0.0);
    for (x, y, pixel) in resized.enumerate_pixels_mut() {
        let pxf = x as f32 + 0.5 - c;
        let pyf = y as f32 + 0.5 - c;
        let qx = pxf.abs() - inner;
        let qy = pyf.abs() - inner;
        let dist = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt()
            + qx.max(qy).min(0.0)
            - r;
        let cov = (0.5 - dist).clamp(0.0, 1.0);
        let a = (pixel[3] as f32 * cov).round() as u8;
        pixel[3] = a;
    }
    osd_core::render::rgba_image_to_pixmap(&resized)
}


fn extract_palette(img: &image::RgbaImage) -> Option<[Rgba; 2]> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let pixels = w as usize * h as usize;
    let mut step = ((pixels as f32 / 8192.0).sqrt().ceil() as u32).max(1);
    if step > w.min(h) {
        step = 1;
    }
    let mut counts = vec![0u32; 4096];
    let mut sums = vec![[0u64; 3]; 4096];
    let mut samples = 0u32;
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let p = img.get_pixel(x, y);
            if p[3] >= 32 {
                let r = p[0];
                let g = p[1];
                let b = p[2];
                let idx = (((r >> 4) as usize) << 8)
                    | (((g >> 4) as usize) << 4)
                    | ((b >> 4) as usize);
                counts[idx] += 1;
                sums[idx][0] += r as u64;
                sums[idx][1] += g as u64;
                sums[idx][2] += b as u64;
                samples += 1;
            }
            x += step;
        }
        y += step;
    }
    if samples == 0 {
        return None;
    }
    let mut bins: Vec<(f32, [f32; 3])> = Vec::new();
    let min_count = ((samples as f32) * 0.0012).max(1.0) as u32;
    for idx in 0..4096 {
        let c = counts[idx];
        if c == 0 || c < min_count {
            continue;
        }
        let s = sums[idx];
        let inv = 1.0 / (c as f32 * 255.0);
        let col = [
            (s[0] as f32 * inv).clamp(0.0, 1.0),
            (s[1] as f32 * inv).clamp(0.0, 1.0),
            (s[2] as f32 * inv).clamp(0.0, 1.0),
        ];
        let mx = col[0].max(col[1]).max(col[2]);
        let mn = col[0].min(col[1]).min(col[2]);
        let sat = if mx > 0.0001 { (mx - mn) / mx } else { 0.0 };
        let brightness = mx;
        // Favor frequent but also colorful/visible bins so dark cover
        // backgrounds do not collapse the gradient to black.
        let score = (c as f32).sqrt() * (0.20 + sat) * (0.25 + brightness);
        bins.push((score, col));
    }
    if bins.is_empty() {
        return None;
    }
    bins.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let a = bins[0].1;
    let mut best_b: Option<(f32, [f32; 3])> = None;
    for (score, c) in bins.iter().skip(1).take(96) {
        let dist = ((c[0] - a[0]).powi(2)
            + (c[1] - a[1]).powi(2)
            + (c[2] - a[2]).powi(2))
        .sqrt()
            / 1.7320508;
        if dist < 0.12 {
            continue;
        }
        let combined = *score * (0.4 + dist);
        if best_b.map(|(s, _)| combined > s).unwrap_or(true) {
            best_b = Some((combined, *c));
        }
    }
    let b = best_b.map(|(_, c)| c).unwrap_or_else(|| {
        let [r, g, b] = a;
        let lum = r + g + b;
        if lum > 1.5 {
            [r * 0.55, g * 0.55, b * 0.55]
        } else {
            [(r + 0.25).min(1.0), (g + 0.25).min(1.0), (b + 0.25).min(1.0)]
        }
    });
    Some([
        Rgba::new(a[0], a[1], a[2], 1.0),
        Rgba::new(b[0], b[1], b[2], 1.0),
    ])
}

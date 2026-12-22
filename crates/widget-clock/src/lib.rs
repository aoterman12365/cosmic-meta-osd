use osd_core::config::{parse_color, val_f32, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;
use std::ffi::CString;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct ClockWidget {
    format: String,
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    text: String,
    revision: u64,
    seconds: bool,
}

impl ClockWidget {
    pub fn new() -> Self {
        Self {
            format: "%H:%M".into(),
            font_size: 12.0,
            text_color: None,
            state_color: None,
            text: String::new(),
            revision: 1,
            seconds: false,
        }
    }

    fn update_text(&mut self) -> bool {
        let next = format_local(&self.format);
        if next != self.text {
            self.text = next;
            self.revision = self.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }
}

impl Default for ClockWidget {
    fn default() -> Self {
        Self::new()
    }
}

fn format_local(fmt: &str) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    let Ok(cfmt) = CString::new(fmt) else {
        return String::new();
    };
    let mut buf = [0u8; 256];
    let n = unsafe {
        libc::strftime(
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            cfmt.as_ptr(),
            &tm,
        )
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

impl Widget for ClockWidget {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn configure(&mut self, cfg: &Value, osd: &OsdConfig) {
        self.format = val_str(Some(cfg), "format", "%H:%M");
        if self.format.is_empty() {
            self.format = "%H:%M".into();
        }
        self.seconds = self.format.contains("%S") || self.format.contains("%T");
        self.font_size = val_f32(Some(cfg), "font_size", osd.bar.font_size).clamp(4.0, 64.0);
        self.text_color = cfg
            .get("text_color")
            .or_else(|| cfg.get("color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color);
        self.state_color = None;
        self.update_text();
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        self.update_text();
        let size = self.size(env.cfg);
        let (w, h) = env
            .text
            .measure(&self.text, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        Some(Size::new(w.ceil(), h.ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let size = self.size(env.cfg);
        let color = self.state_color.or(self.text_color).unwrap_or(env.cfg.bar.text_color);
        let (_, th) = env.text.measure(
            &self.text,
            size,
            WEIGHT_SEMIBOLD,
            &env.cfg.font_family,
            None,
        );
        env.text.draw(
            canvas,
            &self.text,
            rect.x,
            rect.y + (rect.h - th) / 2.0,
            size,
            WEIGHT_SEMIBOLD,
            &env.cfg.font_family,
            color,
            None,
        );
    }

    fn base_revision(&mut self) -> u64 {
        self.revision
    }

    fn tick(&mut self, _now_ms: i64) -> bool {
        self.update_text()
    }

    fn animation_interval_ms(&self) -> Option<u32> {
        if self.seconds {
            Some(250)
        } else {
            Some(1000)
        }
    }
    fn set_state_color(&mut self, color: Option<osd_core::Rgba>) {
        self.state_color = color;
    }

    fn display_text(&self) -> Option<String> {
        let t = self.text.clone();
        if t.is_empty() { None } else { Some(t) }
    }

}

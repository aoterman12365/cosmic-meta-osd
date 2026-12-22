use crate::config::{widget_config, OsdConfig, Rgba};
use crate::icons::IconStore;
use crate::render::{Canvas, Rect, Size};
use crate::runtime::RuntimeState;
use crate::text::TextEngine;
use serde_json::Value;
use std::collections::HashMap;

pub struct MeasureEnv<'a> {
    pub cfg: &'a OsdConfig,
    pub state: &'a RuntimeState,
    pub text: &'a mut TextEngine,
    pub now_ms: i64,
}

pub struct DrawEnv<'a> {
    pub cfg: &'a OsdConfig,
    pub state: &'a RuntimeState,
    pub icons: &'a mut IconStore,
    pub text: &'a mut TextEngine,
    pub now_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClickAction {
    pub hide_osd: bool,
    pub socket: Option<String>,
    pub message: Option<String>,
}

/// Parse a widget's `on_click` configuration object.
pub fn parse_click_action(cfg: &Value) -> Option<ClickAction> {
    let obj = cfg.get("on_click")?.as_object()?;
    let hide_osd = obj
        .get("hide_osd")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let socket = obj
        .get("socket")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let message = obj
        .get("message")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if !hide_osd && socket.is_none() {
        return None;
    }
    Some(ClickAction {
        hide_osd,
        socket,
        message,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetAction {
    ActivateWorkspace { id: i64, name: String },
    FocusWindow { id: String },
    Click(ClickAction),
}

pub trait Widget {
    fn name(&self) -> &'static str;
    fn configure(&mut self, cfg: &Value, osd: &OsdConfig);
    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size>;
    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect);
    /// Draw animated parts on top of the cached static OSD layer.
    fn draw_overlay(&mut self, _env: &mut DrawEnv, _canvas: &mut Canvas, _rect: Rect) {}
    /// Changes to this revision invalidate the cached static layer.
    fn base_revision(&mut self) -> u64 {
        0
    }
    fn is_separator(&self) -> bool {
        false
    }
    fn set_visible(&mut self, _visible: bool) {}
    fn tick(&mut self, _now_ms: i64) -> bool {
        false
    }
    fn animation_interval_ms(&self) -> Option<u32> {
        None
    }
    fn pointer_move(&mut self, _x: f32, _y: f32) -> bool {
        false
    }
    fn pointer_leave(&mut self) -> bool {
        false
    }
    fn click(&mut self, _x: f32, _y: f32) -> Option<WidgetAction> {
        None
    }
    /// Whether this widget handles configured clicks itself (so the generic
    /// whole-widget `on_click` fallback should not also fire).
    fn handles_own_click(&self) -> bool {
        false
    }
    /// Dynamic status color supplied by the content generator (e.g. red when high).
    fn set_state_color(&mut self, _color: Option<Rgba>) {}
    /// Current display text for center-island alerts.
    fn display_text(&self) -> Option<String> {
        None
    }
}

pub type WidgetFactory = fn() -> Box<dyn Widget>;

#[derive(Default)]
pub struct WidgetRegistry {
    factories: HashMap<&'static str, WidgetFactory>,
}

impl WidgetRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, name: &'static str, factory: WidgetFactory) {
        self.factories.insert(name, factory);
    }

    pub fn contains(&self, name: &str) -> bool {
        self.factories.contains_key(name)
    }

    pub fn build(&self, cfg: &OsdConfig) -> Vec<Box<dyn Widget>> {
        self.build_names(&cfg.layout, cfg)
    }

    pub fn build_names(&self, names: &[String], cfg: &OsdConfig) -> Vec<Box<dyn Widget>> {
        let mut out: Vec<Box<dyn Widget>> = Vec::new();
        for entry in names {
            let base = entry.split(':').next().unwrap_or(entry);
            let Some(factory) = self.factories.get(base) else {
                eprintln!("cosmic-meta-osd: unknown widget in bar/layout: {entry}");
                continue;
            };
            let mut widget = factory();
            let wcfg = widget_config(cfg, entry).cloned().unwrap_or(Value::Null);
            widget.configure(&wcfg, cfg);
            out.push(widget);
        }
        out
    }

    /// Reconfigure widgets in place when layout did not change.
    pub fn reconfigure(&self, widgets: &mut [Box<dyn Widget>], cfg: &OsdConfig) {
        for (i, entry) in cfg.layout.iter().enumerate() {
            if let Some(w) = widgets.get_mut(i) {
                let wcfg = widget_config(cfg, entry).cloned().unwrap_or(Value::Null);
                w.configure(&wcfg, cfg);
            }
        }
    }
}


#[cfg(test)]
mod click_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_on_click_action() {
        let cfg = json!({
            "on_click": {
                "hide_osd": true,
                "socket": "tray-popup.sock",
                "message": "open\n"
            }
        });
        let act = parse_click_action(&cfg).unwrap();
        assert!(act.hide_osd);
        assert_eq!(act.socket.as_deref(), Some("tray-popup.sock"));
        assert_eq!(act.message.as_deref(), Some("open\n"));
        assert!(parse_click_action(&json!({"on_click": {}})).is_none());
        assert!(parse_click_action(&json!({"on_click": {"hide_osd": true}})).is_some());
    }
}

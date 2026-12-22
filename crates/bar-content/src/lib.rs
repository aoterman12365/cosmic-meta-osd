use osd_core::config::{val_bool, val_f32, val_i64, val_str, widget_config, OsdConfig, Rgba};
use osd_core::runtime::RuntimeState;
use osd_core::BarItem;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::CString;
use std::time::{SystemTime, UNIX_EPOCH};

struct TriggerState {
    baseline: Option<f32>,
    last_scalar: Option<f32>,
    last_bool: Option<bool>,
    last_kind: Option<String>,
    cooldown_until: i64,
    initialized: bool,
    temp_armed: bool,
    temp_above_count: u32,
}

impl Default for TriggerState {
    fn default() -> Self {
        Self {
            baseline: None,
            last_scalar: None,
            last_bool: None,
            last_kind: None,
            cooldown_until: 0,
            initialized: false,
            temp_armed: true,
            temp_above_count: 0,
        }
    }
}

pub struct BarContent {
    triggers: HashMap<String, TriggerState>,
    danger: HashMap<String, bool>,
    beats: HashMap<String, u64>,
    last_system_updated_ms: i64,
}

impl BarContent {
    pub fn new() -> Self {
        Self {
            triggers: HashMap::new(),
            danger: HashMap::new(),
            beats: HashMap::new(),
            last_system_updated_ms: i64::MIN,
        }
    }

    fn update_semantics(&mut self, cfg: &OsdConfig, state: &RuntimeState, now_ms: i64) {
        let sys = &state.system;
        if !sys.is_fresh(now_ms) || sys.updated_ms == self.last_system_updated_ms {
            return;
        }
        self.last_system_updated_ms = sys.updated_ms;
        for kind in ["cpu", "memory", "temperature", "battery", "network", "volume"] {
            let wcfg = widget_config(cfg, kind).cloned().unwrap_or(Value::Null);
            let acfg = wcfg.get("alert").cloned().unwrap_or(Value::Null);
            let ac = Some(&acfg);
            let st = self.triggers.entry(kind.to_string()).or_default();
            let mut is_danger = false;
            let mut emit = false;
            let mut cooldown_ms = val_i64(ac, "cooldown_ms", default_cooldown(kind)).clamp(100, 60000);
            match kind {
                "temperature" => {
                    if sys.temperature_available {
                        let value = sys.temperature_c;
                        let high_th = val_f32(ac, "high", 85.0);
                        let hysteresis = val_f32(ac, "hysteresis", 5.0).max(0.0);
                        let samples = val_i64(ac, "samples", 3).clamp(1, 20) as u32;
                        is_danger = value >= high_th;
                        if st.temp_armed {
                            if value >= high_th {
                                st.temp_above_count = st.temp_above_count.saturating_add(1);
                                if st.temp_above_count >= samples {
                                    if now_ms >= st.cooldown_until {
                                        emit = true;
                                        st.temp_armed = false;
                                        st.temp_above_count = 0;
                                        cooldown_ms = cooldown_ms.max(60000);
                                        st.cooldown_until = now_ms + cooldown_ms;
                                    } else {
                                        st.temp_above_count = 0;
                                    }
                                }
                            } else {
                                st.temp_above_count = 0;
                            }
                        } else if value <= high_th - hysteresis {
                            st.temp_armed = true;
                            st.temp_above_count = 0;
                        }
                    }
                }
                "cpu" | "memory" => {
                    let (available, value) = match kind {
                        "cpu" => (sys.cpu_available, sys.cpu_percent),
                        _ => (sys.memory_available, sys.memory_percent),
                    };
                    if available {
                        let high_th = val_f32(ac, "high", default_high(kind));
                        let delta = val_f32(ac, "delta", default_delta(kind)).max(0.1);
                        is_danger = value >= high_th;
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.baseline = Some(value);
                                st.last_scalar = Some(value);
                                st.initialized = true;
                            } else {
                                let base = st.baseline.unwrap_or(value);
                                let jump = value - base;
                                let crossed_high = value >= high_th
                                    && st.last_scalar.map(|l| l < high_th).unwrap_or(false);
                                if jump >= delta || crossed_high {
                                    emit = true;
                                }
                                st.baseline = Some(base * 0.85 + value * 0.15);
                                st.last_scalar = Some(value);
                            }
                        }
                    }
                }
                "battery" => {
                    if sys.battery_available {
                        let status = sys.battery_status.to_ascii_lowercase();
                        let charging = status.contains("charging") || status.contains("full");
                        let low_th = val_f32(ac, "low", 15.0);
                        is_danger = sys.battery_percent <= low_th;
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_bool = Some(charging);
                                st.last_scalar = Some(sys.battery_percent);
                                st.initialized = true;
                            } else {
                                let changed = st.last_bool.map(|b| b != charging).unwrap_or(false);
                                let crossed_low = sys.battery_percent <= low_th
                                    && st.last_scalar.map(|p| p > low_th).unwrap_or(false);
                                if changed || crossed_low {
                                    emit = true;
                                    cooldown_ms = cooldown_ms.max(1500);
                                }
                                st.last_bool = Some(charging);
                                st.last_scalar = Some(sys.battery_percent);
                            }
                        }
                    }
                }
                "network" => {
                    if sys.network_available {
                        let connected = sys.network_connected;
                        let kind_str = format!("{}:{}", sys.network_kind, sys.network_interface);
                        is_danger = !connected;
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_bool = Some(connected);
                                st.last_kind = Some(kind_str);
                                st.initialized = true;
                            } else {
                                let changed = st.last_bool.map(|b| b != connected).unwrap_or(false)
                                    || st.last_kind.as_deref() != Some(kind_str.as_str());
                                if changed {
                                    emit = true;
                                }
                                st.last_bool = Some(connected);
                                st.last_kind = Some(kind_str);
                            }
                        }
                    }
                }
                "volume" => {
                    if sys.volume_available {
                        let pct = sys.volume_percent + if sys.volume_muted { 1000.0 } else { 0.0 };
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_scalar = Some(pct);
                                st.initialized = true;
                            } else {
                                let prev = st.last_scalar.unwrap_or(pct);
                                if (pct - prev).abs() >= 2.0 {
                                    emit = true;
                                    cooldown_ms = cooldown_ms.min(350);
                                    st.last_scalar = Some(pct);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            self.danger.insert(kind.to_string(), is_danger);
            if emit {
                if kind != "temperature" {
                    st.cooldown_until = now_ms + cooldown_ms;
                }
                let beat = self.beats.entry(kind.to_string()).or_insert(0);
                *beat += 1;
            }
        }
    }

    pub fn collect(
        &mut self,
        cfg: &OsdConfig,
        state: &RuntimeState,
        now_ms: i64,
        external: &[BarItem],
    ) -> Vec<BarItem> {
        self.update_semantics(cfg, state, now_ms);
        let mut ext: HashMap<String, BarItem> = HashMap::new();
        for item in external {
            if !item.id.is_empty() {
                ext.insert(item.id.clone(), item.clone());
            }
        }
        let mut out = Vec::new();
        let slots = [
            ("left", &cfg.bar.left),
            ("center", &cfg.bar.center),
            ("right", &cfg.bar.right),
        ];
        for (island, list) in slots {
            for (idx, name) in list.iter().enumerate() {
                let base = name.split(':').next().unwrap_or(name);
                if let Some(mut item) = ext.remove(name).or_else(|| ext.remove(base)) {
                    item.island = Some(island.to_string());
                    item.order = Some(idx as i64);
                    item.x_rank = island_rank(island) * 1000 + idx as i64;
                    if item.color.is_none() {
                        item.color = Some(rgba_css(cfg.bar.text_color));
                    }
                    item.visible = item.visible;
                    out.push(item);
                    continue;
                }
                if let Some(mut item) = self.builtin_item(base, island, idx as i64, cfg, state) {
                    item.x_rank = island_rank(island) * 1000 + idx as i64;
                    out.push(item);
                }
            }
        }
        let mut rest: Vec<BarItem> = ext.into_values().collect();
        rest.sort_by_key(|i| (i.island.clone().unwrap_or_default(), i.order.unwrap_or(0), i.id.clone()));
        for mut item in rest {
            let island = item.island.clone().unwrap_or_else(|| "right".into());
            let order = item.order.unwrap_or(0);
            item.x_rank = island_rank(&island) * 1000 + order;
            if item.color.is_none() {
                item.color = Some(rgba_css(cfg.bar.text_color));
            }
            out.push(item);
        }
        out
    }

    fn builtin_item(
        &self,
        name: &str,
        island: &str,
        order: i64,
        cfg: &OsdConfig,
        state: &RuntimeState,
    ) -> Option<BarItem> {
        let sys = &state.system;
        let fresh = sys.is_fresh(now_ms_placeholder());
        let _ = fresh;
        let wcfg = widget_config(cfg, name).cloned().unwrap_or(Value::Null);
        let wc = Some(&wcfg);
        let default_color = rgba_css(cfg.bar.text_color);
        let danger_color = rgba_css(cfg.center_alert.danger_color);
        let is_danger = *self.danger.get(name).unwrap_or(&false);
        let state_color = if is_danger { Some(danger_color.clone()) } else { None };
        let mut icon = val_str(wc, "icon", "");
        let suffix = val_str(wc, "suffix", "");
        let prefix = val_str(wc, "prefix", "");
        let align = val_str(wc, "align", "right");
        let slots_default: u32 = match name {
            "cpu" => 5,
            "memory" => 6,
            "temperature" => 4,
            "volume" => 4,
            "battery" => 5,
            "network" => 2,
            "clock" => 5,
            "bar-workspaces" => 2,
            _ => 0,
        };
        let slots = val_i64(wc, "slots", slots_default as i64).clamp(0, 64) as u32;
        let font = wcfg.get("font").and_then(|v| v.as_str()).map(|s| s.to_string())
            .or_else(|| {
                if name == "network" {
                    None
                } else {
                    None
                }
            });
        let font_size = wcfg.get("font_size").and_then(|v| v.as_f64()).map(|v| v as f32);
        let anchor_center = wcfg
            .get("anchor")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("center"))
            .unwrap_or(false);
        let beat = *self.beats.get(name).unwrap_or(&0);
        let color = state_color.unwrap_or_else(|| default_color.clone());
        let (text, color_out, align_out) = match name {
            "clock" => {
                let fmt = val_str(wc, "format", "%H:%M");
                (format_local(&fmt), default_color, "center".into())
            }
            "bar-workspaces" => {
                let current = state
                    .workspaces
                    .iter()
                    .find(|w| w.active && !w.hidden);
                let text = current
                    .map(|w| if w.index > 0 { w.index.to_string() } else { "1".into() })
                    .unwrap_or_default();
                (text, default_color, "center".into())
            }
            "cpu" => {
                if sys.cpu_available && sys.is_fresh(now_ms_placeholder()) {
                    let num = format_number(sys.cpu_percent, 0, val_bool(wc, "pad_zero", true));
                    (join_icon(&icon, &prefix, &num, &suffix), color, align)
                } else {
                    (join_icon(&icon, &prefix, "--", &suffix), color, align)
                }
            }
            "memory" => {
                if sys.memory_available && sys.is_fresh(now_ms_placeholder()) {
                    let dec = val_i64(wc, "decimals", 1).clamp(0, 3) as usize;
                    let num = format_number(sys.memory_used_gb, dec, val_bool(wc, "pad_zero", true));
                    (join_icon(&icon, &prefix, &num, &suffix), color, align)
                } else {
                    (join_icon(&icon, &prefix, "--", &suffix), color, align)
                }
            }
            "temperature" => {
                if sys.temperature_available && sys.is_fresh(now_ms_placeholder()) {
                    let dec = val_i64(wc, "decimals", 0).clamp(0, 3) as usize;
                    let num = format_number(sys.temperature_c, dec, val_bool(wc, "pad_zero", false));
                    (join_icon(&icon, &prefix, &num, &suffix), color, align)
                } else {
                    (join_icon(&icon, &prefix, "--", &suffix), color, align)
                }
            }
            "battery" => {
                if sys.battery_available && sys.is_fresh(now_ms_placeholder()) {
                    if sys.battery_status.to_ascii_lowercase().contains("charging") {
                        icon = "C".to_string();
                    }
                    let dec = val_i64(wc, "decimals", 0).clamp(0, 3) as usize;
                    let num = format_number(sys.battery_percent, dec, val_bool(wc, "pad_zero", true));
                    (join_icon(&icon, &prefix, &num, &suffix), color, align)
                } else {
                    (join_icon(&icon, &prefix, "--", &suffix), color, align)
                }
            }
            "volume" => {
                if sys.volume_available && sys.is_fresh(now_ms_placeholder()) {
                    if sys.volume_muted {
                        icon = "$".to_string();
                    }
                    let num = format_number(sys.volume_percent, 0, val_bool(wc, "pad_zero", true));
                    (join_icon(&icon, &prefix, &num, &suffix), color, align)
                } else {
                    let shown_icon = if icon.is_empty() { "S".to_string() } else { icon.clone() };
                    (join_icon(&shown_icon, &prefix, "--", &suffix), color, align)
                }
            }
            "network" => {
                let glyph = val_str(wc, "glyph", "\u{f1eb}");
                let label = val_str(wc, "wifi_label", "WLAN");
                let show_label = val_bool(wc, "show_label", false);
                let text = if !sys.network_available || !sys.is_fresh(now_ms_placeholder()) {
                    "--".into()
                } else if show_label {
                    if !sys.network_connected {
                        val_str(wc, "offline_label", "OFF")
                    } else {
                        match sys.network_kind.as_str() {
                            "ethernet" => val_str(wc, "ethernet_label", "ETH"),
                            _ => label,
                        }
                    }
                } else {
                    glyph
                };
                let col = if sys.network_connected && sys.network_available {
                    default_color
                } else {
                    rgba_css(Rgba { a: 0.55, ..cfg.bar.text_color })
                };
                (text, col, "center".into())
            }
            _ => return None,
        };
        if text.trim().is_empty() {
            return None;
        }
        Some(BarItem {
            id: name.to_string(),
            text,
            font,
            font_size,
            weight: Some(600),
            color: Some(color_out),
            island: Some(island.to_string()),
            order: Some(order),
            slots: Some(slots),
            align: Some(align_out),
            anchor_center,
            beat,
            visible: true,
            x_rank: 0,
        })
    }
}

fn now_ms_placeholder() -> i64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec * 1000 + ts.tv_nsec / 1_000_000
}

fn island_rank(island: &str) -> i64 {
    match island {
        "left" => 0,
        "center" => 1,
        _ => 2,
    }
}

fn join_icon(icon: &str, prefix: &str, num: &str, suffix: &str) -> String {
    let mut s = String::new();
    if !icon.is_empty() {
        s.push_str(icon);
        s.push(' ');
    }
    s.push_str(prefix);
    s.push_str(num);
    s.push_str(suffix);
    s
}

fn format_number(value: f32, decimals: usize, pad_zero: bool) -> String {
    let mut num = format!("{:.*}", decimals, value);
    if pad_zero {
        let integer_len = num.split('.').next().unwrap_or("").len();
        if integer_len == 1 {
            num.insert(0, '0');
        }
    }
    num
}

fn rgba_css(c: Rgba) -> String {
    format!(
        "rgba({}, {}, {}, {:.3})",
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        c.a.clamp(0.0, 1.0)
    )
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

fn default_delta(kind: &str) -> f32 {
    match kind {
        "cpu" => 22.0,
        "memory" => 6.0,
        "temperature" => 6.0,
        _ => 10.0,
    }
}
fn default_high(kind: &str) -> f32 {
    match kind {
        "cpu" => 78.0,
        "memory" => 88.0,
        "temperature" => 82.0,
        _ => 90.0,
    }
}
fn default_cooldown(kind: &str) -> i64 {
    match kind {
        "cpu" => 4500,
        "memory" => 7000,
        "temperature" => 60000,
        "battery" => 2500,
        "network" => 2000,
        "volume" => 450,
        _ => 3000,
    }
}

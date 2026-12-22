use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const STATE_STALE_MS: i64 = 3000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub minimized: bool,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub activated: bool,
    #[serde(default)]
    pub sticky: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub index: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub urgent: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub windows: Vec<WindowInfo>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeState {
    pub meta_held: bool,
    pub fullscreen: bool,
    pub updated_ms: i64,
    pub workspaces: Vec<WorkspaceInfo>,
    pub system: SystemInfo,
    pub tray: TrayInfo,
}

#[derive(Deserialize, Default)]
struct StateFile {
    #[serde(default)]
    meta_held: bool,
    #[serde(default)]
    fullscreen: bool,
    #[serde(default)]
    updated_ms: i64,
    #[serde(default)]
    workspaces: Vec<WorkspaceInfo>,
}

pub fn parse_state(text: &str) -> Option<RuntimeState> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    if !root.is_object() {
        return None;
    }
    let f: StateFile = serde_json::from_value(root).ok()?;
    let mut workspaces = f.workspaces;
    for (i, w) in workspaces.iter_mut().enumerate() {
        if w.index <= 0 {
            w.index = i as i64 + 1;
        }
    }
    Some(RuntimeState {
        meta_held: f.meta_held,
        fullscreen: f.fullscreen,
        updated_ms: f.updated_ms,
        workspaces,
        system: SystemInfo::default(),
        tray: TrayInfo::default(),
    })
}

impl RuntimeState {
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        if !self.meta_held || self.updated_ms <= 0 {
            return false;
        }
        if now_ms >= self.updated_ms && now_ms - self.updated_ms > STATE_STALE_MS {
            return false;
        }
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemInfo {
    pub parsed: bool,
    pub updated_ms: i64,
    pub battery_available: bool,
    pub battery_percent: f32,
    pub battery_status: String,
    pub temperature_available: bool,
    pub temperature_c: f32,
    pub cpu_available: bool,
    pub cpu_percent: f32,
    pub memory_available: bool,
    pub memory_percent: f32,
    pub memory_used_gb: f32,
    pub memory_total_gb: f32,
    pub network_available: bool,
    pub network_connected: bool,
    pub network_kind: String,
    pub network_interface: String,
    pub network_rx_bps: f64,
    pub network_tx_bps: f64,
    pub volume_available: bool,
    pub volume_percent: f32,
    pub volume_muted: bool,
}

impl SystemInfo {
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        if !self.parsed || self.updated_ms <= 0 {
            return false;
        }
        if now_ms >= self.updated_ms && now_ms - self.updated_ms > 5000 {
            return false;
        }
        true
    }
}

fn j_f32(v: Option<&serde_json::Value>, key: &str, def: f32) -> f32 {
    match v.and_then(|v| v.get(key)) {
        Some(serde_json::Value::Number(n)) => n.as_f64().map(|x| x as f32).unwrap_or(def),
        Some(serde_json::Value::String(s)) => s.parse::<f32>().unwrap_or(def),
        _ => def,
    }
}

fn j_bool(v: Option<&serde_json::Value>, key: &str, def: bool) -> bool {
    match v.and_then(|v| v.get(key)) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => def,
    }
}

pub fn parse_system(text: &str) -> Option<SystemInfo> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    if !root.is_object() {
        return None;
    }
    let battery = root.get("battery");
    let temperature = root.get("temperature");
    let cpu = root.get("cpu");
    let memory = root.get("memory");
    let network = root.get("network");
    let volume = root.get("volume");
    let updated_ms = root
        .get("updated_ms")
        .and_then(|v| v.as_i64())
        .or_else(|| root.get("updated_ms").and_then(|v| v.as_f64()).map(|x| x as i64))
        .unwrap_or(0);
    Some(SystemInfo {
        parsed: true,
        updated_ms,
        battery_available: j_bool(battery, "available", false),
        battery_percent: j_f32(battery, "percent", 0.0).clamp(0.0, 100.0),
        battery_status: battery
            .and_then(|v| v.get("status"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        temperature_available: j_bool(temperature, "available", false),
        temperature_c: j_f32(temperature, "celsius", 0.0),
        cpu_available: j_bool(cpu, "available", false),
        cpu_percent: j_f32(cpu, "percent", 0.0).clamp(0.0, 100.0),
        memory_available: j_bool(memory, "available", false),
        memory_percent: j_f32(memory, "percent", 0.0).clamp(0.0, 100.0),
        memory_used_gb: j_f32(memory, "used_gb", 0.0).max(0.0),
        memory_total_gb: j_f32(memory, "total_gb", 0.0).max(0.0),
        network_available: j_bool(network, "available", false),
        network_connected: j_bool(network, "connected", false),
        network_kind: network
            .and_then(|v| v.get("kind"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        network_interface: network
            .and_then(|v| v.get("interface"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        network_rx_bps: j_f32(network, "rx_bps", 0.0) as f64,
        network_tx_bps: j_f32(network, "tx_bps", 0.0) as f64,
        volume_available: j_bool(volume, "available", false),
        volume_percent: j_f32(volume, "percent", 0.0).clamp(0.0, 150.0),
        volume_muted: j_bool(volume, "muted", false),
    })
}

#[derive(Clone, Debug, Default)]
pub struct IconsFile {
    pub icon_px: u32,
    pub theme: String,
    pub icons: HashMap<String, String>,
}

pub fn parse_icons(text: &str) -> Option<IconsFile> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    if !root.is_object() {
        return None;
    }
    let mut out = IconsFile::default();
    out.icon_px = root.get("icon_px").and_then(|v| v.as_u64()).unwrap_or(64) as u32;
    out.theme = root
        .get("theme")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if let Some(obj) = root.get("icons").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(path) = v.as_str() {
                if !path.is_empty() {
                    out.icons.insert(k.clone(), path.to_string());
                }
            }
        }
    }
    Some(out)
}

#[derive(Clone, Debug)]
pub struct RuntimePaths {
    pub runtime_dir: PathBuf,
    pub state_path: PathBuf,
    pub icons_path: PathBuf,
    pub system_path: PathBuf,
    pub config_path: PathBuf,
}

impl RuntimePaths {
    pub fn from_env() -> Self {
        let runtime_dir = env_nonempty("COSMIC_META_OSD_RUNTIME_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                env_nonempty("XDG_RUNTIME_DIR")
                    .map(|p| PathBuf::from(p).join("cosmic-meta-osd"))
            })
            .unwrap_or_else(|| {
                PathBuf::from(format!("/tmp/cosmic-meta-osd-{}", unsafe { libc::getuid() }))
            });
        let config_path = env_nonempty("COSMIC_META_OSD_CONFIG")
            .map(PathBuf::from)
            .or_else(|| {
                env_nonempty("XDG_CONFIG_HOME")
                    .map(|p| PathBuf::from(p).join("cosmic-meta-osd/config.json"))
            })
            .or_else(|| {
                env_nonempty("HOME")
                    .map(|p| PathBuf::from(p).join(".config/cosmic-meta-osd/config.json"))
            })
            .unwrap_or_else(|| PathBuf::from("/tmp/cosmic-meta-osd/config.json"));
        Self {
            state_path: runtime_dir.join("state.json"),
            icons_path: runtime_dir.join("icons.json"),
            system_path: runtime_dir.join("system.json"),
            runtime_dir,
            config_path,
        }
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

pub fn read_file_limited(path: &Path, max_bytes: u64) -> Option<String> {
    let md = fs::metadata(path).ok()?;
    if !md.is_file() || md.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Monotonic clock in milliseconds, matching `CLOCK_MONOTONIC`.
pub fn monotonic_ms() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as i64 * 1000 + ts.tv_nsec as i64 / 1_000_000
}


#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayItemInfo {
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon_path: Option<String>,
    pub icon_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayInfo {
    pub parsed: bool,
    pub updated_ms: i64,
    pub items: Vec<TrayItemInfo>,
}

impl TrayInfo {
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        if !self.parsed || self.updated_ms <= 0 {
            return false;
        }
        if now_ms >= self.updated_ms && now_ms - self.updated_ms > 10_000 {
            return false;
        }
        true
    }
}

pub fn parse_tray(text: &str) -> Option<TrayInfo> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    if !root.is_object() {
        return None;
    }
    let updated_ms = root.get("updated_ms").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut items = Vec::new();
    if let Some(arr) = root.get("items").and_then(|v| v.as_array()) {
        for v in arr {
            let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            items.push(TrayItemInfo {
                id,
                title: v.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                status: v.get("status").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                icon_path: v.get("icon_path").and_then(|x| x.as_str()).map(|s| s.to_string()),
                icon_name: v.get("icon_name").and_then(|x| x.as_str()).map(|s| s.to_string()),
            });
        }
    }
    Some(TrayInfo {
        parsed: true,
        updated_ms,
        items,
    })
}

#[cfg(test)]
mod tray_tests {
    use super::*;

    #[test]
    fn parse_tray_items_and_defaults() {
        let info = parse_tray(r#"{
          "version": 1,
          "updated_ms": 1234,
          "items": [
            {"id":"app","title":"App","status":"Active","icon_path":"/run/x/a.png","icon_name":"app"},
            {"id":"attn","title":null,"status":"NeedsAttention"},
            {"id":""}
          ]
        }"#).unwrap();
        assert!(info.parsed);
        assert_eq!(info.updated_ms, 1234);
        assert_eq!(info.items.len(), 2);
        assert_eq!(info.items[0].icon_path.as_deref(), Some("/run/x/a.png"));
        assert_eq!(info.items[1].title, "");
        assert!(info.items[1].icon_path.is_none());
        assert!(parse_tray("[]").is_none());
    }
}

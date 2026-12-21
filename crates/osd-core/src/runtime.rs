use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const STATE_STALE_MS: i64 = 3000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeState {
    pub meta_held: bool,
    pub updated_ms: i64,
    pub workspaces: Vec<WorkspaceInfo>,
    pub scratchpad: Vec<WindowInfo>,
}

#[derive(Deserialize, Default)]
struct StateFile {
    #[serde(default)]
    meta_held: bool,
    #[serde(default)]
    updated_ms: i64,
    #[serde(default)]
    workspaces: Vec<WorkspaceInfo>,
    #[serde(default)]
    scratchpad: Vec<WindowInfo>,
}

pub fn parse_state(text: &str) -> Option<RuntimeState> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    if !root.is_object() {
        return None;
    }
    let f: StateFile = serde_json::from_value(root).ok()?;
    Some(RuntimeState {
        meta_held: f.meta_held,
        updated_ms: f.updated_ms,
        workspaces: f.workspaces,
        scratchpad: f.scratchpad,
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

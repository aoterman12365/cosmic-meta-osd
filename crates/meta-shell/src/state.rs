use serde::{Deserialize, Serialize};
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeState {
    pub meta_held: bool,
    pub fullscreen: bool,
    pub updated_ms: i64,
    pub workspaces: Vec<WorkspaceInfo>,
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
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if !value.is_object() {
        return None;
    }
    let f: StateFile = serde_json::from_value(value).ok()?;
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

#[derive(Clone, Debug)]
pub struct RuntimePaths {
    pub runtime_dir: PathBuf,
    pub state_path: PathBuf,
    pub config_path: PathBuf,
}

impl RuntimePaths {
    pub fn from_env() -> Self {
        let runtime_dir = env_nonempty("META_SHELL_RUNTIME_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                env_nonempty("XDG_RUNTIME_DIR")
                    .map(|p| PathBuf::from(p).join("meta-shell"))
            })
            .unwrap_or_else(|| {
                PathBuf::from(format!("/tmp/meta-shell-{}", unsafe { libc::getuid() }))
            });
        let config_path = env_nonempty("META_SHELL_CONFIG")
            .map(PathBuf::from)
            .or_else(|| {
                env_nonempty("XDG_CONFIG_HOME")
                    .map(|p| PathBuf::from(p).join("meta-shell/config.json"))
            })
            .or_else(|| {
                env_nonempty("HOME")
                    .map(|p| PathBuf::from(p).join(".config/meta-shell/config.json"))
            })
            .unwrap_or_else(|| PathBuf::from("/tmp/meta-shell/config.json"));
        Self {
            state_path: runtime_dir.join("state.json"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_state_reads_meta_hold_and_workspaces() {
        let state = parse_state(
            r#"{
              "meta_held": true,
              "fullscreen": false,
              "updated_ms": 1234,
              "workspaces": [
                { "id": 1, "name": "one", "active": true, "windows": [] },
                { "id": 2, "name": "two" }
              ]
            }"#,
        )
        .unwrap();
        assert!(state.meta_held);
        assert_eq!(state.updated_ms, 1234);
        assert_eq!(state.workspaces.len(), 2);
        assert_eq!(state.workspaces[0].index, 1);
        assert_eq!(state.workspaces[1].index, 2);
        assert!(parse_state("[]").is_none());
    }
}

use crate::spec::StyleProps;
use osd_core::config::parse_color;
use osd_core::Rgba;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Insets {
    #[serde(default)]
    pub left: f32,
    #[serde(default)]
    pub right: f32,
    #[serde(default)]
    pub top: f32,
    #[serde(default)]
    pub bottom: f32,
}

impl Insets {
    pub fn x(&self) -> f32 {
        self.left + self.right
    }

    pub fn y(&self) -> f32 {
        self.top + self.bottom
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SkinState {
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub opacity: Option<f32>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Skin {
    #[serde(default)]
    pub image: Option<String>,
    /// Image pixels per logical pixel. A 2x asset uses `scale: 2`.
    #[serde(default = "default_skin_scale")]
    pub scale: f32,
    /// 9-slice corner sizes in logical pixels.
    #[serde(default)]
    pub slice: Insets,
    /// Where child content is placed inside the node's body rect.
    #[serde(default)]
    pub content_insets: Insets,
    /// Transparent/shadow area that extends outside the body rect.
    #[serde(default)]
    pub outsets: Insets,
    #[serde(default)]
    pub states: HashMap<String, SkinState>,
}

fn default_skin_scale() -> f32 {
    1.0
}

impl Default for Skin {
    fn default() -> Self {
        Self {
            image: None,
            scale: 1.0,
            slice: Insets::default(),
            content_insets: Insets::default(),
            outsets: Insets::default(),
            states: HashMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ResolvedSkin<'a> {
    pub skin: &'a Skin,
    pub image: Option<&'a str>,
    pub opacity: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Theme {
    #[serde(default)]
    pub colors: HashMap<String, String>,
    #[serde(default)]
    pub styles: HashMap<String, StyleProps>,
    #[serde(default)]
    pub skins: HashMap<String, Skin>,
    /// Base directory for relative asset paths. Relative to the theme file.
    #[serde(default)]
    pub asset_root: Option<String>,
    #[serde(skip)]
    pub base_dir: PathBuf,
}

impl Theme {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let base_dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        Self::parse(&text, base_dir)
    }

    pub fn parse(text: &str, base_dir: PathBuf) -> Result<Self, String> {
        let mut theme: Theme = serde_json::from_str(text).map_err(|e| e.to_string())?;
        theme.base_dir = base_dir;
        Ok(theme)
    }

    pub fn resolve_color(&self, value: &str) -> Option<Rgba> {
        if let Some(c) = parse_color(value) {
            return Some(c);
        }
        self.colors
            .get(value)
            .and_then(|s| parse_color(s))
    }

    pub fn theme_color(&self, name: &str, fallback: &str) -> Rgba {
        self.resolve_color(name)
            .or_else(|| self.resolve_color(fallback))
            .unwrap_or(Rgba::new(1.0, 1.0, 1.0, 1.0))
    }

    pub fn resolve_skin(&self, name: &str, state: Option<&str>) -> Option<ResolvedSkin<'_>> {
        let skin = self.skins.get(name)?;
        let state_def = state.and_then(|s| skin.states.get(s));
        let image = state_def
            .and_then(|s| s.image.as_deref())
            .or(skin.image.as_deref());
        let opacity = state_def
            .and_then(|s| s.opacity)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        Some(ResolvedSkin {
            skin,
            image,
            opacity,
        })
    }

    pub fn resolve_asset(&self, path: &str) -> PathBuf {
        let path = Path::new(path);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        let mut base = self.base_dir.clone();
        if let Some(root) = self.asset_root.as_deref() {
            let root = Path::new(root);
            if root.is_absolute() {
                base = root.to_path_buf();
            } else {
                base.push(root);
            }
        }
        base.join(path)
    }
}

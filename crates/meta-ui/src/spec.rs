use serde::de::{self, Deserializer};
use serde::Deserialize;
use std::fmt;

pub const UI_SPEC_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize)]
pub struct UiSpec {
    #[serde(default = "default_spec_version")]
    pub version: u32,
    pub root: Node,
}

impl UiSpec {
    pub fn parse(text: &str) -> Result<Self, String> {
        let spec: UiSpec = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if spec.version != UI_SPEC_VERSION {
            return Err(format!(
                "unsupported ui spec version {} (expected {})",
                spec.version, UI_SPEC_VERSION
            ));
        }
        Ok(spec)
    }
}

fn default_spec_version() -> u32 {
    UI_SPEC_VERSION
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dim {
    Auto,
    Px(f32),
}

impl Dim {
    pub fn px(self) -> Option<f32> {
        match self {
            Dim::Auto => None,
            Dim::Px(v) => Some(v),
        }
    }
}

impl<'de> Deserialize<'de> for Dim {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DimVisitor;
        impl<'de> de::Visitor<'de> for DimVisitor {
            type Value = Dim;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a pixel number/string or \"auto\"")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Dim, E> {
                Ok(Dim::Px(v as f32))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Dim, E> {
                Ok(Dim::Px(v as f32))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Dim, E> {
                Ok(Dim::Px(v as f32))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Dim, E> {
                let s = v.trim();
                if s.eq_ignore_ascii_case("auto") || s.is_empty() {
                    return Ok(Dim::Auto);
                }
                let raw = s.strip_suffix("px").unwrap_or(s).trim();
                raw.parse::<f32>()
                    .map(Dim::Px)
                    .map_err(|_| E::custom(format!("invalid dimension: {v}")))
            }
        }
        deserializer.deserialize_any(DimVisitor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

impl Default for Align {
    fn default() -> Self {
        Self::Start
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
}

impl Default for Justify {
    fn default() -> Self {
        Self::Start
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

impl Default for TextAlign {
    fn default() -> Self {
        Self::Left
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextVAlign {
    #[serde(alias = "ink")]
    Visual,
    Line,
}

impl Default for TextVAlign {
    fn default() -> Self {
        Self::Visual
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct BackgroundGradient {
    #[serde(default)]
    pub angle: f32,
    pub start: String,
    pub end: String,
    #[serde(default = "default_gradient_opacity")]
    pub opacity: f32,
}

fn default_gradient_opacity() -> f32 {
    1.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    Contain,
    Cover,
    Stretch,
}

impl Default for Fit {
    fn default() -> Self {
        Self::Contain
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutMode {
    Row,
    Column,
    Stack,
}

impl Default for LayoutMode {
    fn default() -> Self {
        Self::Stack
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Row,
    Column,
    Stack,
    Grid,
    Panel,
    Text,
    Image,
    Rectangle,
    Bar,
    Dots,
    Clock,
    Levels,
    Spacer,
}

impl NodeKind {
    pub fn is_container(self) -> bool {
        matches!(
            self,
            NodeKind::Row | NodeKind::Column | NodeKind::Stack | NodeKind::Grid | NodeKind::Panel
        )
    }
}

impl<'de> Deserialize<'de> for NodeKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "row" => Ok(NodeKind::Row),
            "column" | "col" => Ok(NodeKind::Column),
            "stack" => Ok(NodeKind::Stack),
            "grid" => Ok(NodeKind::Grid),
            "panel" => Ok(NodeKind::Panel),
            "text" => Ok(NodeKind::Text),
            "image" => Ok(NodeKind::Image),
            "rectangle" | "rect" => Ok(NodeKind::Rectangle),
            "bar" => Ok(NodeKind::Bar),
            "dots" => Ok(NodeKind::Dots),
            "clock" => Ok(NodeKind::Clock),
            "levels" => Ok(NodeKind::Levels),
            "spacer" => Ok(NodeKind::Spacer),
            other => Err(de::Error::custom(format!(
                "unknown ui node type: {other}"
            ))),
        }
    }
}

/// Shared visual/layout properties. All fields are optional so a node can
/// inherit defaults from a named theme style and override only what it needs.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct StyleProps {
    pub width: Option<Dim>,
    pub height: Option<Dim>,
    pub padding_x: Option<f32>,
    pub padding_y: Option<f32>,
    pub spacing: Option<f32>,
    pub align: Option<Align>,
    pub justify: Option<Justify>,
    pub grow: Option<f32>,
    pub visible: Option<bool>,
    pub opacity: Option<f32>,

    pub skin: Option<String>,
    pub background: Option<String>,
    pub background_gradient: Option<BackgroundGradient>,
    pub radius: Option<f32>,
    pub border_width: Option<f32>,
    pub border_color: Option<String>,

    pub color: Option<String>,
    pub track_color: Option<String>,
    pub font_family: Option<String>,
    pub font_size: Option<f32>,
    pub font_weight: Option<u16>,
    pub text_align: Option<TextAlign>,
    pub text_valign: Option<TextVAlign>,

    pub dot_radius: Option<f32>,
    pub dot_gap: Option<f32>,
    pub rows: Option<u32>,
    pub columns: Option<u32>,
    pub min_fraction: Option<f32>,
    pub min: Option<f32>,
    pub max: Option<f32>,

    /// Minimum text width reserved as N digit slots (measured using "0").
    pub slots: Option<u32>,
    /// Row with this layout centers the child marked `anchor_center` and makes
    /// the row width symmetric around that child.
    pub center_symmetric: Option<bool>,
    /// Child marker used with `center_symmetric`.
    pub anchor_center: Option<bool>,
    /// Override the parent's cross-axis alignment for this child.
    pub align_self: Option<Align>,
    /// Fraction of the parent's content height (used by separators/stretchers).
    pub height_fraction: Option<f32>,

    /// Accent color for primitives with a secondary color (clock second hand).
    pub accent_color: Option<String>,
    pub show_ticks: Option<bool>,
    pub show_hands: Option<bool>,
    pub show_second_hand: Option<bool>,
}

impl StyleProps {
    /// Apply `other` on top of `self`; every Some value in `other` wins.
    pub fn overlay(&mut self, other: &StyleProps) {
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(
                    if other.$field.is_some() {
                        self.$field = other.$field.clone();
                    }
                )*
            };
        }
        take!(
            width,
            height,
            padding_x,
            padding_y,
            spacing,
            align,
            justify,
            grow,
            visible,
            opacity,
            skin,
            background,
            background_gradient,
            radius,
            border_width,
            border_color,
            color,
            track_color,
            font_family,
            font_size,
            font_weight,
            text_align,
            text_valign,
            dot_radius,
            dot_gap,
            rows,
            columns,
            min_fraction,
            min,
            max,
            slots,
            center_symmetric,
            anchor_center,
            align_self,
            height_fraction,
            accent_color,
            show_ticks,
            show_hands,
            show_second_hand,
        );
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Action {
    Id(String),
    Ipc(IpcAction),
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IpcAction {
    #[serde(default)]
    pub hide_osd: bool,
    #[serde(default)]
    pub socket: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Node {
    #[serde(rename = "type")]
    pub kind: NodeKind,
    pub id: Option<String>,
    pub style: Option<String>,
    pub action: Option<Action>,
    pub state: Option<String>,
    pub text: Option<String>,
    pub src: Option<String>,
    pub fit: Option<Fit>,
    pub value: Option<f32>,
    pub mask: Option<u64>,
    pub values: Option<Vec<f32>>,
    pub layout: Option<LayoutMode>,
    #[serde(default)]
    pub children: Vec<Node>,
    #[serde(flatten)]
    pub props: StyleProps,
}

impl Node {
    pub fn resolved_props(&self, theme: &crate::theme::Theme) -> StyleProps {
        let mut props = self
            .style
            .as_deref()
            .and_then(|name| theme.styles.get(name))
            .cloned()
            .unwrap_or_default();
        props.overlay(&self.props);
        props
    }

    pub fn layout_mode(&self) -> LayoutMode {
        match self.kind {
            NodeKind::Row => LayoutMode::Row,
            NodeKind::Column => LayoutMode::Column,
            NodeKind::Stack => LayoutMode::Stack,
            NodeKind::Panel => self.layout.unwrap_or(LayoutMode::Stack),
            NodeKind::Grid => LayoutMode::Stack,
            _ => LayoutMode::Stack,
        }
    }
}

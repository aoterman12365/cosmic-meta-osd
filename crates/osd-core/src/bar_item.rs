use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Generic bar display message. The bar only renders what is in this message;
/// it does not know what the text, glyph, font or color mean semantically.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct BarItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub weight: Option<u16>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub island: Option<String>,
    #[serde(default)]
    pub order: Option<i64>,
    #[serde(default)]
    pub slots: Option<u32>,
    #[serde(default)]
    pub align: Option<String>,
    #[serde(default)]
    pub anchor_center: bool,
    #[serde(default)]
    pub beat: u64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(skip)]
    pub x_rank: i64,
}

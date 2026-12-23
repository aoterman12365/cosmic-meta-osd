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
    pub valign: Option<String>,
    #[serde(default)]
    pub anchor_center: bool,
    #[serde(default)]
    pub beat: u64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(skip)]
    pub x_rank: i64,
}

#[cfg(test)]
mod tests {
    use super::BarItem;

    #[test]
    fn visible_defaults_true_and_fields_roundtrip() {
        let item: BarItem = serde_json::from_str(r#"{"id":"wifi","text":"x"}"#).unwrap();
        assert!(item.visible);
        assert_eq!(item.beat, 0);
        assert_eq!(item.text, "x");

        let full = BarItem {
            id: "temperature".into(),
            text: "T 86".into(),
            font: Some("Maple Mono".into()),
            font_size: Some(13.0),
            weight: Some(600),
            color: Some("#ff6b6b".into()),
            island: Some("left".into()),
            order: Some(2),
            slots: Some(4),
            align: Some("right".into()),
            valign: Some("line".into()),
            anchor_center: true,
            beat: 7,
            visible: true,
            x_rank: 0,
        };
        let text = serde_json::to_string(&full).unwrap();
        let back: BarItem = serde_json::from_str(&text).unwrap();
        assert_eq!(back.id, full.id);
        assert_eq!(back.text, full.text);
        assert_eq!(back.font, full.font);
        assert_eq!(back.color, full.color);
        assert_eq!(back.island, full.island);
        assert_eq!(back.slots, full.slots);
        assert_eq!(back.beat, 7);
        assert!(back.anchor_center);
    }
}

//! Lightweight canvas, text and color primitives shared by meta-ui and the
//! meta-shell host.

pub mod color;
pub mod render;
pub mod text;

pub use color::{parse_color, Rgba};
pub use render::{Canvas, Rect, RENDER_SCALE, Size};
pub use text::{TextEngine, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, WEIGHT_SEMIBOLD};

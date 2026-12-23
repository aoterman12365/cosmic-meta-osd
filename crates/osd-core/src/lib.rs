pub mod config;
pub mod render;
pub mod runtime;
pub mod text;

pub use config::{load_config, parse_config, widget_config, HotEdgeConfig, OsdConfig, Rgba};
pub use render::{Canvas, Rect, Size, RENDER_SCALE};
pub use runtime::{
    monotonic_ms, parse_state, read_file_limited, RuntimePaths, RuntimeState, WindowInfo,
    WorkspaceInfo, STATE_STALE_MS,
};
pub use text::{TextEngine, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, WEIGHT_SEMIBOLD};
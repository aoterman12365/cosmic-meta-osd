pub mod bar_item;
pub mod config;
pub mod icons;
pub mod render;
pub mod runtime;
pub mod text;
pub mod widget;

pub use bar_item::BarItem;
pub use config::{load_config, parse_config, widget_config, HotEdgeConfig, OsdConfig, Rgba};
pub use icons::IconStore;
pub use render::{Canvas, Rect, Size, RENDER_SCALE};
pub use runtime::{
    monotonic_ms, parse_icons, parse_state, parse_system, parse_tray, read_file_limited, IconsFile,
    RuntimePaths, RuntimeState, SystemInfo, TrayInfo, TrayItemInfo, WindowInfo, WorkspaceInfo,
    STATE_STALE_MS,
};
pub use text::{TextEngine, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, WEIGHT_SEMIBOLD};
pub use widget::{
    parse_click_action, ClickAction, DrawEnv, MeasureEnv, Widget, WidgetAction, WidgetFactory,
    WidgetRegistry,
};

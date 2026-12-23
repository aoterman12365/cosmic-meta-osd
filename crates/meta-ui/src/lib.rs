//! Lightweight declarative overlay UI runtime.
//!
//! `meta-ui` turns a small JSON component tree plus a theme/skin file into
//! pixels on an existing `osd_core::Canvas`. It deliberately has no script
//! language, no CSS cascade and no window management: the host owns Wayland
//! surfaces and action delivery, while generators only emit data.

pub mod assets;
pub mod layout;
pub mod render;
pub mod spec;
pub mod template;
pub mod theme;

pub use layout::{compute_layout, Hit, LayoutNode, LayoutTree};
pub use osd_core::{Rect, Size};
pub use render::UiRuntime;
pub use spec::{
    Action, Align, BackgroundGradient, Dim, Fit, IpcAction, Justify, LayoutMode, Node, NodeKind,
    StyleProps, TextAlign, TextVAlign, UiSpec, UI_SPEC_VERSION,
};
pub use template::{compile_template, DataStore, Template, TEMPLATE_VERSION};
pub use theme::{Insets, ResolvedSkin, Skin, SkinState, Theme};

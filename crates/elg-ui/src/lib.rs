//! The view layer: views, the elements they are mounted as, layout, and the dispatch of input to
//! them.

mod environment;
mod grid;
mod layout;
mod modifiers;
mod prop;
mod shapes;
mod tree;
mod view;

pub use environment::{Environment, EnvironmentKey, EnvironmentScope, EnvironmentValues};
pub use grid::{GridItem, GridKind, GridTrack, grid_tracks_length, resolve_grid_tracks};
pub use layout::{DEFAULT_STACK_SPACING, Layout, aligned_position};
pub use modifiers::{
    ContentMode, FlexibleFrameOptions, FrameOptions, LayoutChild, LayoutModifier, ViewExt,
};
pub use prop::{IntoProp, Prop};
pub use shapes::Rectangle;
pub use tree::{Change, DispatchGuard, ElementId, ElementKind, Tree, TreeRef, WeakTreeRef};
pub use view::{Component, Group, IntoView, LowerContext, Mount, View, ViewNode};

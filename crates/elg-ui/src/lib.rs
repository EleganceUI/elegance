//! The view layer: views, the elements they are mounted as, layout, and the dispatch of input to
//! them.

mod accessibility;
mod async_image;
mod canvas;
mod controls;
mod decoration;
mod effects;
mod environment;
mod events;
mod floating;
mod floating_layer;
mod floating_view;
mod icon;
mod icons;
mod image;
mod layout;
mod menu;
mod menu_bar;
mod menu_picker;
mod navigation;
mod navigation_style;
mod paint;
mod popover;
mod popup_host;
mod raster;
mod scroll;
mod shapes;
mod split;
mod stacks;
mod text;
mod theme;
mod tokens;
mod tooltip;
mod tree;
mod video;
mod view;
mod window;

pub use accessibility::inspect::{DETAIL_LIMIT, InspectRow, InspectedTree, Inspection, detail_of};
pub use accessibility::{
    AccessNode, AccessRole, AccessTarget, AccessTree, AccessibilityAction, AccessibilityActionKind,
    AccessibilityExt, AccessibilityInfo, AccessibilitySpec, ToggleState, access_id,
    build_accessibility_tree, element_of_access_id, perform_access_request,
};
pub use async_image::{
    AsyncImageOptions, AsyncImagePhase, ImageCacheOptions, async_image, async_image_with,
    clear_image_cache, set_image_cache,
};
pub use canvas::{GraphicsContext, canvas};
pub use controls::button::{
    AnyButtonStyle, BorderedButtonStyle, Button, ButtonConfiguration, ButtonExt, ButtonStyle,
    ButtonStyleKey, IntoLabel, PlainButtonStyle, ProminentButtonStyle,
};
pub use controls::checkbox::{
    AnyCheckboxStyle, BoxCheckboxStyle, Checkbox, CheckboxConfiguration, CheckboxExt,
    CheckboxStyle, CheckboxStyleKey,
};
pub use controls::control::IntoBinding;
pub use controls::number_input::{
    AnyNumberInputStyle, BoxNumberInputStyle, NumberInput, NumberInputConfiguration,
    NumberInputExt, NumberInputStyle, NumberInputStyleKey, PlainNumberInputStyle, default_format,
    default_parse,
};
pub use controls::picker::{
    AnyPickerStyle, Picker, PickerConfiguration, PickerExt, PickerStyle, PickerStyleKey,
    SegmentedPickerStyle,
};
pub use controls::progress::{
    AnyProgressStyle, CircularProgressStyle, DefaultProgressStyle, LinearProgressStyle, Progress,
    ProgressConfiguration, ProgressExt, ProgressStyle, ProgressStyleKey, RING_PERIOD,
};
pub use controls::row_selection::{
    AnyRowStyle, HighlightRowStyle, PlainRowStyle, RowConfiguration, RowSelectedKey, RowStyle,
    RowStyleExt, RowStyleKey, Selection, SelectionExt, SelectionKey, SelectionOptions,
};
pub use controls::separator::Separator;
pub use controls::slider::{
    AnySliderStyle, KnobSliderStyle, Slider, SliderConfiguration, SliderExt, SliderStyle,
    SliderStyleKey,
};
pub use controls::toggle::{
    AnyToggleStyle, SwitchToggleStyle, Toggle, ToggleConfiguration, ToggleExt, ToggleStyle,
    ToggleStyleKey,
};
pub use decoration::{BackdropExt, BackdropOptions, DecorationExt, DecorationOptions};
pub use effects::{
    AnchorOptions, BlurOptions, ColorFilter, Effects, EffectsExt, FewerEffectsKey, ShadowOptions,
};
pub use elg_media::{FeedSender, VideoFeed};
pub use environment::clipboard::{ClipboardBackend, ClipboardHandle, ClipboardKey};
pub use environment::environment_ext::{EnvironmentExt, EnvironmentModifier};
pub use environment::prop::{IntoProp, Number, Prop};
pub use environment::{Environment, EnvironmentKey, EnvironmentScope, EnvironmentValues};
pub use events::dispatcher::EventDispatcher;
pub use events::drop::{DropExt, DropOptions};
pub use events::event_element::{DisabledKey, HoverDelayKey};
pub use events::focus::{FocusKey, FocusManager, TextInputState};
pub use events::gestures::{
    DragEvent, DragGesture, DragOptions, Gesture, LongPressGesture, LongPressOptions,
    MagnifyGesture, PhasedGesture, RotateGesture, TwoFingerDoubleTapGesture,
};
pub use events::handlers::EventExt;
pub use events::target::{EventBinding, EventTarget};
pub use events::{
    ClickEvent, ClickOptions, EventHandler, EventPhase, EventResult, FocusRole, GestureOptions,
    GesturePriority, GestureRecognizer, HoverDelay, KeyEvent, KeyKind, MagnifyEvent, PointerEvent,
    PointerKind, PointerStyle, RotateEvent, ScrollEvent, TextInputEvent,
};
pub use floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingPlacement, PopupMotion, place_floating,
};
pub use floating_layer::{
    ContainerLayerKey, FloatingContainerExt, FloatingLayer, FloatingLayerKey, MenuLevelKey,
    window_layer,
};
pub use floating_view::FloatingExt;
pub use icon::{Icon, icon};
pub use icons::{
    IconFont, IconNames, IconSetOptions, IconVariant, register_icon_fonts, register_icon_set,
    set_default_icon_set,
};
pub use image::{Image, Label};
pub use layout::container::{ContainerLayout, container};
pub use layout::layout_value::{LayoutKey, LayoutValueExt};
pub use layout::modifiers::{
    AspectRatioOptions, ContentMode, FlexibleFrameOptions, FrameOptions, LayoutChild,
    LayoutModifier, PaddingOptions, ViewExt,
};
pub use layout::size_observer::SizeObserverExt;
pub use layout::{DEFAULT_STACK_SPACING, Layout, aligned_position};
pub use menu::{
    AnyMenuStyle, ContextMenuExt, DefaultMenuStyle, Menu, MenuButton, MenuButtonOptions,
    MenuConfiguration, MenuItem, MenuItemConfiguration, MenuStyle, MenuStyleExt, MenuStyleKey,
    PlainMenuStyle, Submenu,
};
pub use menu_bar::{
    KeyboardShortcut, MenuBar, MenuBarItem, MenuItemShown, MenuRequest, MenuRole, MenuSource,
    edit_key, find_menu_item, match_shortcut, menu_bar_view, resolve_menus, shortcut_text,
    standard_shortcut,
};
pub use menu_picker::MenuPickerStyle;
pub use navigation::{NavigationStack, NavigationStackOptions, PageTransition, RouteTitle};
pub use navigation_style::{
    AnyNavigationStackStyle, BarNavigationStackStyle, BarNavigationStackStyleOptions,
    NavigationStackConfiguration, NavigationStackStyle, NavigationStackStyleExt,
    NavigationStackStyleKey, PlainNavigationStackStyle,
};
pub use paint::DisplayList;
pub use popover::{
    AnyPopoverStyle, DefaultPopoverStyle, PlainPopoverStyle, PopoverConfiguration, PopoverExt,
    PopoverOptions, PopoverStyle, PopoverStyleKey,
};
pub use popup_host::{PopupHost, PopupHostKey, PopupRequest};
pub use raster::{
    ImageInfo, ImageLimits, ImageSource, decode_image, max_texture_side, probe_image,
    set_max_texture_side,
};
pub use scroll::{ScrollAxes, ScrollPosition, ScrollView};
pub use shapes::{Capsule, Circle, IntoShape, PathShapeOptions, Rectangle, Shape, ShapeExt};
pub use split::{
    ColumnWidth, HSplitView, NavigationSplitView, NavigationSplitViewOptions, SplitViewOptions,
    VSplitView,
};
pub use stacks::grid::{GridItem, GridKind, GridTrack, grid_tracks_length, resolve_grid_tracks};
pub use stacks::grid_view::{Grid, GridCell, GridExt, GridRow, HGrid, VGrid};
pub use stacks::lazy::{LazyHStack, LazyVStack, StackSeparators};
pub use stacks::{HStack, HStackLayout, Spacer, VStack, VStackLayout, ZStack, ZStackLayout};
pub use text::font::{Font, FontExt, FontKey, Fonts, FontsKey, Weight};
pub use text::run_style::{RunStyle, TextRun, TextSpan};
pub use text::selection::SelectionSlot;
pub use text::styled_text::StyledText;
pub use text::text_field::{
    AnyTextFieldStyle, PlainTextFieldStyle, RoundedBorderTextFieldStyle, TextArea, TextField,
    TextFieldConfiguration, TextFieldExt, TextFieldStyle, TextFieldStyleKey,
};
pub use text::{Text, TextAlignment};
pub use theme::{
    BlurTokens, ColorScheme, ColorSchemeKey, ForegroundKey, Theme, ThemeBlur, ThemeColor,
    ThemeColors, ThemeKey, TintExt, TintKey,
};
pub use tokens::{
    FillLayer, ShadowToken, Token, TokenKind, TokenSet, TokenValue, Tokens, TokensExt, TokensKey,
};
pub use tooltip::{
    AnyTooltipStyle, DefaultTooltipStyle, PlainTooltipStyle, TooltipConfiguration, TooltipExt,
    TooltipOptions, TooltipStyle, TooltipStyleKey,
};
pub use tree::frame::{Frame, build_frame};
pub use tree::{Change, DispatchGuard, ElementId, ElementKind, Tree, TreeRef, WeakTreeRef};
pub use video::{CameraView, GpuImageView, VideoControls, VideoFeedView, VideoView};
pub use view::branch::If;
pub use view::foreach::{ForEach, IntoItemKey, ItemKey};
pub use view::lifecycle::LifecycleExt;
pub use view::transition::{
    AnimationValue, ImplicitAnimationExt, LayoutAnimationExt, TransitionExt, Watch,
};
pub use view::view_modifier::{
    DecorationModifier, DecorationPlacement, EffectModifier, EventModifier, Handler,
    ModifierProtocolsExt, ViewModifier, ViewModifierExt,
};
pub use view::when::when;
pub use view::{Component, Group, IntoView, LowerContext, Mount, View, ViewNode};
pub use window::window_controls::{WindowControls, WindowControlsStyle};
pub use window::window_host::{WindowHost, WindowKey, WindowRef};

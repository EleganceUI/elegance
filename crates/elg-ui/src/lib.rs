//! The view layer: views, the elements they are mounted as, layout, and the dispatch of input to
//! them.

// The attribute names `::elg_ui`, the crate it is used in.
extern crate self as elg_ui;

use eleganceui_macros::dot_helpers;

mod accessibility;
mod controls;
mod environment;
mod events;
mod floating;
mod graphics;
mod keymap;
mod layout;
mod menus;
mod navigation;
mod router;
mod scroll;
mod stacks;
mod styles;
mod text;
mod tree;
mod view;
#[cfg(feature = "webview")]
mod webview;
mod window;

pub use accessibility::inspect::{
    BoxMetrics, DETAIL_LIMIT, InspectBadges, InspectRow, InspectedTree, Inspection,
    LayoutGuideKind, detail_of,
};
pub use accessibility::{
    AccessNode, AccessRole, AccessTarget, AccessTree, AccessibilityAction, AccessibilityActionKind,
    AccessibilityExt, AccessibilityInfo, AccessibilitySpec, LiveRegion, ToggleState, access_id,
    build_accessibility_tree, element_of_access_id, perform_access_request,
};
pub use controls::button::{
    AnyButtonStyle, BorderedButtonStyle, Button, ButtonConfiguration, ButtonStyle, ButtonStyleKey,
    IntoLabel, PlainButtonStyle, ProminentButtonStyle,
};
pub use controls::checkbox::{
    AnyCheckboxStyle, BoxCheckboxStyle, Checkbox, CheckboxConfiguration, CheckboxStyle,
    CheckboxStyleKey,
};
pub use controls::color_picker::{
    AnyColorPickerStyle, ColorPicker, ColorPickerConfiguration, ColorPickerStyle,
    ColorPickerStyleKey, DefaultColorPickerStyle,
};
pub use controls::combo_box::{
    AnyComboBoxStyle, ComboBox, ComboBoxConfiguration, ComboBoxStyle, ComboBoxStyleKey,
    DefaultComboBoxStyle,
};
pub use controls::control::IntoBinding;
pub use controls::disclosure::{
    AnyDisclosureGroupStyle, DefaultDisclosureGroupStyle, DisclosureGroup,
    DisclosureGroupConfiguration, DisclosureGroupStyle, DisclosureGroupStyleKey,
};
pub use controls::link::{
    AnyLinkStyle, DefaultLinkStyle, Link, LinkConfiguration, LinkExt, LinkStyle, LinkStyleKey,
    OpenUrlHandler, OpenUrlKey, PlainLinkStyle,
};
pub use controls::number_input::{
    AnyNumberInputStyle, BoxNumberInputStyle, NumberInput, NumberInputConfiguration,
    NumberInputStyle, NumberInputStyleKey, PlainNumberInputStyle, default_format, default_parse,
};
pub use controls::picker::{
    AnyPickerStyle, Picker, PickerConfiguration, PickerStyle, PickerStyleKey, RadioPickerStyle,
    SegmentedPickerStyle,
};
pub use controls::progress::{
    AnyProgressStyle, CircularProgressStyle, DefaultProgressStyle, LinearProgressStyle, Progress,
    ProgressConfiguration, ProgressStyle, ProgressStyleKey, RING_PERIOD, RING_SWEEP,
};
pub use controls::range_slider::{
    AnyRangeSliderStyle, KnobRangeSliderStyle, RangeSlider, RangeSliderConfiguration,
    RangeSliderStyle, RangeSliderStyleKey, RangeThumb,
};
pub use controls::row_selection::{
    AnyRowStyle, HighlightRowStyle, PlainRowStyle, RowConfiguration, RowSelectedKey, RowStyle,
    RowStyleKey, Selection, SelectionController, SelectionExt, SelectionKey, SelectionOptions,
};
pub use controls::separator::Separator;
pub use controls::slider::{
    AnySliderStyle, KnobSliderStyle, Slider, SliderConfiguration, SliderStyle, SliderStyleKey,
};
pub use controls::stepper::{
    AnyStepperStyle, DefaultStepperStyle, Stepper, StepperConfiguration, StepperStyle,
    StepperStyleKey,
};
pub use controls::table::{
    AnyTableStyle, DefaultTableStyle, SortOrder, Table, TableColumn, TableConfiguration, TableSort,
    TableStyle, TableStyleKey, TableWidth,
};
pub use controls::tabs::{
    AnyTabViewStyle, Tab, TabPlacement, TabView, TabViewConfiguration, TabViewStyle,
    TabViewStyleKey, UnderlineTabViewStyle,
};
pub use controls::toggle::{
    AnyToggleStyle, SwitchToggleStyle, Toggle, ToggleConfiguration, ToggleStyle, ToggleStyleKey,
};
pub use elg_geometry::{LayoutDirection, SafeAreaInsets};
pub use elg_media::{FeedSender, VideoFeed};
pub use elg_platform::PointerSource;
pub use elg_text::TextDirection;
pub use environment::clipboard::{ClipboardBackend, ClipboardHandle, ClipboardImage, ClipboardKey};
pub use environment::environment_ext::{EnvironmentExt, EnvironmentModifier};
pub use environment::prop::{IntoProp, IntoRadii, Number, Prop};
pub use environment::system::{
    DynamicTypeScaleKey, LayoutDirectionKey, ReducedMotionKey, SafeAreaInsetsKey, TextScaleKey,
};
pub use environment::{Environment, EnvironmentKey, EnvironmentScope, EnvironmentValues};
pub use events::dispatcher::{EventDispatcher, KeyTaken};
pub use events::drag_drop::{
    DragActivation, DragOutcome, DraggableExt, DraggableOptions, DropDestinationExt,
    DropDestinationOptions,
};
pub use events::drop::{DropExt, DropOptions};
pub use events::event_element::{DisabledKey, HoverDelayKey};
pub use events::focus::{
    FocusHandle, FocusKey, FocusManager, FocusScopeKey, FocusVisibleKey, SavedFocus, TextInputState,
};
pub use events::focus_ring::{FocusRingKey, FocusRingStyle, FocusRingTokens};
pub use events::focus_scope::{FocusExt, FocusScopeOptions, FocusTrapOptions};
pub use events::gestures::{
    DragAxis, DragEvent, DragGesture, DragOptions, Gesture, LongPressGesture, LongPressOptions,
    MagnifyGesture, PhasedGesture, RotateGesture, TwoFingerDoubleTapGesture,
};
pub use events::handlers::EventExt;
pub use events::target::{EventBinding, EventTarget};
pub use events::{
    ClickEvent, ClickOptions, EventHandler, EventPhase, EventResult, FocusRole, GestureOptions,
    GesturePriority, GestureRecognizer, HoverDelay, KeyEvent, KeyKind, MagnifyEvent, PointerEvent,
    PointerKind, PointerStyle, RotateEvent, ScrollEvent, TextInputEvent,
};
pub use floating::alert::{
    AlertAction, AlertConfiguration, AlertExt, AlertOptions, AlertRole, AlertStyle, AlertStyleKey,
    AnyAlertStyle, DefaultAlertStyle,
};
pub use floating::floating_layer::{
    ContainerLayerKey, FloatingContainerExt, FloatingLayer, FloatingLayerKey, Inlay, MenuLevelKey,
    SheetInFront, window_layer,
};
pub use floating::floating_view::FloatingExt;
pub use floating::opened_from::{OpenedFrom, OpenedFromKey};
pub use floating::popover::{
    AnyPopoverStyle, DefaultPopoverStyle, PlainPopoverStyle, PopoverConfiguration, PopoverExt,
    PopoverOptions, PopoverStyle, PopoverStyleKey,
};
pub use floating::popup_host::{PopupHost, PopupHostKey, PopupRequest};
pub use floating::sheet::{
    AnySheetStyle, DefaultSheetStyle, PlainSheetStyle, SheetConfiguration, SheetExt, SheetOptions,
    SheetStyle, SheetStyleKey,
};
pub use floating::tooltip::{
    AnyTooltipStyle, DefaultTooltipStyle, PlainTooltipStyle, TooltipConfiguration, TooltipExt,
    TooltipOptions, TooltipStyle, TooltipStyleKey,
};
pub use floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingOverflow, FloatingPlacement, FloatingSide, PopupMotion, place_floating,
};
pub use graphics::async_image::{
    AsyncImageOptions, AsyncImagePhase, ImageCacheOptions, async_image, async_image_with,
    clear_image_cache, set_image_cache,
};
pub use graphics::canvas::{GraphicsContext, canvas};
pub use graphics::decoration::{
    BackdropExt, BackdropOptions, BorderOptions, DecorationExt, DecorationOptions, FillMask,
    IntoMask, OutlineOptions, ViewMask,
};
pub use graphics::effects::{
    AnchorOptions, BlurOptions, ColorFilter, CornerRadiiOptions, Effects, EffectsExt,
    FewerEffectsKey, HitTestTransformedKey, ShadowOptions,
};
pub use graphics::icon::{Icon, icon};
pub use graphics::icons::{
    IconFont, IconFontDownloads, IconNames, IconSetOptions, IconVariant, register_icon_fonts,
    register_icon_set, set_default_icon_set,
};
pub use graphics::image::{Image, ImageInterpolation, ImageRenderingMode, Label};
pub use graphics::keyframes::{
    CubicKeyframe, KeyframeAnimatorExt, KeyframeAnimatorOptions, KeyframeTrack, LinearKeyframe,
    MoveKeyframe, SpringKeyframe, keyframe_tracks_from_views,
};
pub use graphics::paint::DisplayList;
pub use graphics::raster::{
    DecodedFrame, DecodedImage, ImageInfo, ImageLimits, ImageLoopCount, ImageSource, decode_image,
    decode_image_frames, max_texture_side, probe_image, set_max_texture_side,
};
pub use graphics::shapes::{
    Capsule, Circle, IntoShape, PathShapeOptions, Rectangle, Shape, ShapeExt, StrokeOptions,
    StrokePaintOrder,
};
pub use graphics::svg::{Svg, SvgDocument, SvgSource};
pub use graphics::timeline::{PhaseAnimator, TimelineContext, TimelineView, ValueKeyframeAnimator};
pub use graphics::video::{CameraView, GpuImageView, VideoControls, VideoFeedView, VideoView};
pub use keymap::{KeyBinding, KeyContext, KeySequence, Keymap, KeymapError};
pub use layout::container::{CachedLayout, ContainerLayout, cached_container, container};
pub use layout::fits::ViewThatFits;
pub use layout::geometry::{CoordinateSpace, GeometryExt, GeometryProxy, GeometryReader};
pub use layout::layout_value::{LayoutKey, LayoutValueExt};
pub use layout::matched_geometry::{
    MatchedGeometryExt, MatchedGeometryOptions, MatchedGeometryProperties, Namespace, NamespaceId,
};
pub use layout::modifiers::{
    AspectRatioOptions, ContainerRelativeFrameOptions, ContentMode, FlexibleFrameOptions,
    FrameOptions, LayoutAxes, LayoutChild, LayoutModifier, PaddingOptions, RelativeFrameOptions,
    ViewExt,
};
pub use layout::size_observer::SizeObserverExt;
pub use layout::{DEFAULT_STACK_SPACING, Layout, aligned_position, aligned_position_in};
pub use menus::menu::{
    AnyMenuStyle, ContextMenuExt, ContextMenuOptions, DefaultMenuStyle, Menu, MenuButton,
    MenuButtonOptions, MenuConfiguration, MenuItem, MenuItemConfiguration, MenuItemDestructiveKey,
    MenuItemHighlightedKey, MenuStyle, MenuStyleKey, PlainMenuStyle, Submenu,
};
pub use menus::menu_bar::{
    KeyboardShortcut, MenuBar, MenuBarItem, MenuBarKey, MenuBarPlacement, MenuBarView,
    MenuItemShown, MenuRequest, MenuRole, MenuSource, edit_key, find_menu_item, match_shortcut,
    menu_bar_view, resolve_menus, shortcut_text, standard_shortcut,
};
pub use menus::menu_bar_style::{
    DefaultMenuBarStyle, MenuBarConfiguration, MenuBarStyle, MenuBarTitleConfiguration,
};
pub use menus::menu_picker::MenuPickerStyle;
pub use navigation::navigation_style::{
    AnyNavigationStackStyle, BarNavigationStackStyle, BarNavigationStackStyleOptions,
    NavigationStackConfiguration, NavigationStackStyle, NavigationStackStyleKey,
    PlainNavigationStackStyle,
};
pub use navigation::split::{
    ColumnWidth, HSplitView, NavigationSplitView, NavigationSplitViewOptions, PaneExt,
    SplitViewOptions, VSplitView,
};
pub use navigation::{NavigationStack, NavigationStackOptions, PageTransition, RouteTitle};
pub use router::{
    DeepLinkChannel, DeepLinkKey, GuardHandle, LayoutLayer, LayoutStack, MAX_PATH_SEGMENTS,
    MAX_QUERY_PARAMS, MAX_URL_LENGTH, NavigateAnswer, NavigateRequest, NavigationDirection,
    NavigationGuard, Navigator, OpenInNewWindowHandler, OpenInNewWindowKey, Routable, RouteParam,
    RouteRestParam, Router, RouterKey, Slot, UntypedRoute, UrlPath, bind_navigation_stack,
    route_helpers,
};
pub use scroll::{
    ScrollAxes, ScrollExt, ScrollMetrics, ScrollPhase, ScrollPosition, ScrollSnapBehavior,
    ScrollSnapRequest, ScrollView,
};
pub use stacks::flow::{HFlow, HFlowLayout, VFlow, VFlowLayout};
pub use stacks::grid::{GridItem, GridKind, GridTrack, grid_tracks_length, resolve_grid_tracks};
pub use stacks::grid_view::{Grid, GridCell, GridExt, GridRow, HGrid, VGrid};
pub use stacks::lazy::{LazyHStack, LazyVStack, StackSeparators};
pub use stacks::section::Section;
pub use stacks::{HStack, HStackLayout, Spacer, VStack, VStackLayout, ZStack, ZStackLayout};
pub use styles::control_style::{ControlStyle, ControlStyleExt};
pub use styles::redacted::{RedactedExt, RedactedKey, RedactionStyleKey};
pub use styles::theme::{
    BlurTokens, ColorScheme, ColorSchemeKey, ForegroundKey, ForegroundStyleKey, Theme, ThemeBlur,
    ThemeColor, ThemeColors, ThemeKey, TintExt, TintKey,
};
pub use styles::tokens::{
    FillLayer, ShadowToken, Token, TokenKind, TokenSet, TokenValue, Tokens, TokensExt, TokensKey,
};
pub use text::font::{Font, FontExt, FontKey, Fonts, FontsKey, Weight};
pub use text::format::TextFormat;
pub use text::selection::SelectionSlot;
pub use text::sources::{
    register_emoji_font_data, register_emoji_font_file, register_font_data, register_font_file,
    register_font_url,
};
pub use text::text_field::{
    AnyTextFieldStyle, PlainTextFieldStyle, RoundedBorderTextFieldStyle, TextArea, TextEdit,
    TextField, TextFieldConfiguration, TextFieldStyle, TextFieldStyleKey, TextSelection,
};
pub use text::typography::{
    FontFeaturesKey, ItalicKey, LineHeight, LineHeightKey, LineLimitKey, LineSpacingKey,
    StrikethroughKey, TextAlignmentKey, TextExt, TextShadowKey, TextShadowOptions, TextStrokeKey,
    TrackingKey, TruncationModeKey, UnderlineKey,
};
pub use text::{
    Text, TextAlignment, TextFontFeature as FontFeature, TextTruncationMode as TruncationMode,
};
pub use tree::frame::{Frame, build_frame};
pub use tree::{Change, DispatchGuard, ElementId, ElementKind, Tree, TreeRef, WeakTreeRef};
pub use view::branch::If;
pub use view::foreach::{ForEach, IntoItemKey, ItemKey};
pub use view::lifecycle::{LifecycleExt, ObservedValue, OnChangeOptions};
pub use view::task::{BackgroundFuture, TaskContext, TaskHandle, TaskToken};
pub use view::transition::{
    AnimationValue, ImplicitAnimationExt, LayoutAnimationExt, TransitionExt, Watch,
};
pub use view::view_modifier::{
    DecorationModifier, DecorationPlacement, EffectModifier, EventModifier, Handler,
    ModifierProtocolsExt, ViewModifier, ViewModifierExt,
};
pub use view::when::when;
pub use view::{Component, Group, IntoView, LowerContext, Mount, View, ViewNode};
#[cfg(feature = "webview")]
pub use webview::{
    AutoplayPolicy, CookieSameSite, CookiesCallback, CustomProtocolHandler, DownloadDecision,
    DownloadRequest, EvalResultCallback, IntoWebViewSource, MAX_COOKIE_FIELD_BYTES,
    MAX_CUSTOM_HEADERS, MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES, MAX_IPC_BYTES, MAX_PROFILE_NAME_BYTES,
    MAX_URL_BYTES, NavigationDecision, NavigationDecisionRequest, NewWindowDecision,
    NewWindowRequest, StorageEntriesCallback, StorageGetCallback, StorageKeysCallback,
    UnavailableWebViewBackend, WebStorageHandle, WebStorageKind, WebView, WebViewBackend,
    WebViewBounds, WebViewCallbacks, WebViewConfig, WebViewCookie, WebViewDataKinds, WebViewError,
    WebViewHandle, WebViewHostKey, WebViewId, WebViewInstance, WebViewLoadEvent, WebViewProfile,
    WebViewRequest, WebViewResponse, WebViewSource,
};
pub use window::window_controls::{WindowControls, WindowControlsStyle};
pub use window::window_host::{WindowHost, WindowKey, WindowRef};

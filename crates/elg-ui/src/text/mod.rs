//! The text view: a string in a font and a colour, laid out in the room it is given.

pub(crate) mod bundled;
pub(crate) mod draft;
pub(crate) mod editor;
pub(crate) mod field_state;
pub(crate) mod flow;
pub(crate) mod font;
pub(crate) mod format;
pub(crate) mod geometry;
pub(crate) mod selection;
pub(crate) mod sources;
pub(crate) mod text_field;
pub(crate) mod typography;
mod whole;
#[allow(dead_code)]
pub(crate) mod wipe;

use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::drag_drop::DEFAULT_MINIMUM_DISTANCE;
use crate::events::event_element::{DisabledKey, InControlKey, PointerStyleGivenKey};
use crate::events::focus::FocusKey;
use crate::events::target::EventBinding;
use crate::events::{
    EventHandler, EventResult, GestureOptions, GestureRecognizer, HoverDelay, PointerEvent,
    PointerKind, PointerStyle, contains,
};
use crate::ext::BasicView;
use crate::ext::EnvironmentExt;
use crate::floating::tooltip::TOOLTIP_DELAY;
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::styles::redacted::{RedactedKey, paint_text_placeholder, redaction_prop};
use crate::styles::theme::ForegroundStyleKey;
use crate::text::flow::{Flow, Shown, WithinText};
use crate::text::font::{Font, FontKey, Fonts, FontsKey, Weight};
use crate::text::format::{Format, Formatting, TextFormat, Wrap, selection_of};
use crate::text::selection::{Selectable, SelectionSlot, selection_color};
use crate::text::typography::{
    FontFeaturesKey, FontOverrides, ItalicKey, LayoutCache, LayoutCacheKey, LineHeight,
    StrikethroughKey, TextDecorationOptions, TextShadowOptions, TextStyle, TextStyleOverrides,
    TrackingKey, UnderlineKey, text_stroke_prop,
};
use crate::text::whole::WholeText;
use crate::tree::{Change, DragRegionRole, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animated;
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle, TextShadow};
use elg_platform::{PointerButton, PointerSource};
use elg_reactive::untrack;
use elg_render::display::{Command, GlyphRun, RectCommand, TextLook, run_backgrounds, run_lines};
use elg_text::{
    FieldKind, FontFeature, LayoutOptions, TextLayout, TruncationMode, paragraph_around,
    word_around,
};
use std::cell::RefCell;
use std::rc::Rc;

pub use elg_text::{
    FontFeature as TextFontFeature, TextAlignment, TruncationMode as TextTruncationMode,
};

/// Whether the view is in a text, as a [`Link`](crate::Link) in one is: it is drawn as part of what is
/// written there.
pub(crate) struct InTextKey;

impl EnvironmentKey for InTextKey {
    type Value = bool;

    const NAME: &'static str = "elg.in_text";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// The highlight of the text that the view is in.
struct HighlightKey;

impl EnvironmentKey for HighlightKey {
    type Value = Option<Color>;

    const NAME: &'static str = "elg.highlight";

    fn default_value(_: &EnvironmentValues) -> Option<Color> {
        None
    }
}

/// Text in the font and the foreground colour of its environment, unless it is given others.
///
/// Other views can be in it, and are laid out as part of what is written: `Text { … }` in `elg!`, and
/// [`child`](Self::child) elsewhere. A `Text` and a [`Link`](crate::Link) flow and wrap with the
/// sentence, in the style of the text around them but for what they set themselves; any other view is in
/// the line as one piece, at its own size, with its text on the line's.
///
/// ```ignore
/// Text {
///     Text("Build ")
///     Text("succeeded").bold().foreground_style(.success)
///     Text(". ")
///     Link("Inspect output", open_log)
/// }
/// ```
///
/// Parts of a text that is one string are given a style, or a view in their place, by
/// [`format`](Self::format).
#[derive(Clone)]
pub struct Text {
    content: Prop<String>,
    font: FontOverrides,
    foreground: Option<Prop<ShapeStyle>>,
    highlight: Option<Prop<Color>>,
    style: TextStyleOverrides,
    selectable: Option<Prop<bool>>,
    children: Vec<View>,
    format: Option<Format>,
}

impl PartialEq for Text {
    /// A text with a format is another one each time it is made, as functions cannot be compared.
    fn eq(&self, other: &Self) -> bool {
        self.content == other.content
            && self.font == other.font
            && self.foreground == other.foreground
            && self.highlight == other.highlight
            && self.style == other.style
            && self.selectable == other.selectable
            && self.children.len() == other.children.len()
            && self
                .children
                .iter()
                .zip(&other.children)
                .all(|(child, other)| child.same_as(other))
            && match (&self.format, &other.format) {
                (None, None) => true,
                (Some(format), Some(other)) => Rc::ptr_eq(format, other),
                _ => false,
            }
    }
}

#[crate::dot_helpers]
impl Text {
    pub fn new(content: impl IntoProp<String>) -> Self {
        Self {
            content: content.into_prop(),
            font: FontOverrides::default(),
            foreground: None,
            highlight: None,
            style: TextStyleOverrides::default(),
            selectable: None,
            children: Vec::new(),
            format: None,
        }
    }

    /// Puts a view in the text, after its own content and the views before.
    pub fn child(mut self, child: impl IntoView) -> Self {
        self.children.push(child.into_view());

        self
    }

    /// Puts views in the text, in order: what the block of `Text { … }` is in `elg!`.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoView>) -> Self {
        self.children
            .extend(children.into_iter().map(IntoView::into_view));

        self
    }

    /// Has `format` say what is different about parts of the content: what is styled, and what a view is
    /// in the place of ([`TextFormat`]). It runs again when the content changes, or state that it reads.
    ///
    /// The same function formats what is edited, with [`TextField::format`](crate::TextField::format) and
    /// [`TextArea::format`](crate::TextArea::format).
    pub fn format(mut self, format: impl Fn(&TextFormat) + 'static) -> Self {
        self.format = Some(Rc::new(format));

        self
    }

    /// The font of this text, whatever the environment says.
    pub fn font(mut self, font: impl IntoProp<Font>) -> Self {
        self.font.font = Some(font.into_prop());

        self
    }

    /// The family of the font of this text, one that was registered, which keeps its size and weight.
    pub fn font_family(mut self, family: impl IntoProp<String>) -> Self {
        self.font.family = Some(family.into_prop());

        self
    }

    /// The weight of the font of this text, which keeps its size and family.
    pub fn font_weight(mut self, weight: impl IntoProp<Weight>) -> Self {
        self.font.weight = Some(weight.into_prop());

        self
    }

    pub fn bold(self) -> Self {
        self.font_weight(Weight::Bold)
    }

    /// Sets whether this text uses an italic face, keeping its family, size, and weight.
    pub fn italic(mut self, italic: impl IntoProp<bool>) -> Self {
        self.font.italic = Some(italic.into_prop());

        self
    }

    /// Uses tabular (equal-width) figures (`tnum = 1`) for this text.
    pub fn monospaced_digits(self) -> Self {
        self.font_feature(FontFeature::TABULAR_FIGURES)
    }

    /// Enables or configures an OpenType feature for this text.
    pub fn font_feature(mut self, feature: impl IntoProp<FontFeature>) -> Self {
        let feature = feature.into_prop();
        let prop = match feature.static_value() {
            Some(&value) => Prop::Value(vec![value]),
            None => Prop::from_environment(move |environment| vec![feature.get(environment)]),
        };

        self.font.features.push(prop);

        self
    }

    /// Configures multiple OpenType features for this text.
    pub fn font_features(mut self, features: impl IntoProp<Vec<FontFeature>>) -> Self {
        self.font.features.push(features.into_prop());

        self
    }

    /// The fill style (colour, gradient, or backdrop) of this text, whatever the environment says.
    pub fn foreground_style(mut self, style: impl IntoProp<ShapeStyle>) -> Self {
        self.foreground = Some(style.into_prop());

        self
    }

    /// Draws a rounded highlight behind this text, as a marker does.
    pub fn highlight(mut self, color: impl IntoProp<Color>) -> Self {
        self.highlight = Some(color.into_prop());

        self
    }

    /// Draws an underline beneath this text while `underline` is true.
    pub fn underline(self, underline: impl IntoProp<bool>) -> Self {
        self.underline_with(underline, |options| options)
    }

    /// The same, in a color and a style of its own.
    pub fn underline_with(
        mut self,
        underline: impl IntoProp<bool>,
        options: impl FnOnce(TextDecorationOptions) -> TextDecorationOptions,
    ) -> Self {
        self.style.underline = Some(options(TextDecorationOptions::default()).line(underline));

        self
    }

    /// Draws a strikethrough line across this text while `strikethrough` is true.
    pub fn strikethrough(self, strikethrough: impl IntoProp<bool>) -> Self {
        self.strikethrough_with(strikethrough, |options| options)
    }

    /// The same, in a color and a style of its own.
    pub fn strikethrough_with(
        mut self,
        strikethrough: impl IntoProp<bool>,
        options: impl FnOnce(TextDecorationOptions) -> TextDecorationOptions,
    ) -> Self {
        self.style.strikethrough =
            Some(options(TextDecorationOptions::default()).line(strikethrough));

        self
    }

    /// Draws a shadow behind the glyphs of this text.
    pub fn text_shadow(mut self, shadow: impl IntoProp<TextShadow>) -> Self {
        self.style.shadow = Some(shadow.into_prop());

        self
    }

    /// Draws a shadow behind the glyphs of this text configured from [`TextShadowOptions`].
    pub fn text_shadow_with(
        self,
        options: impl FnOnce(TextShadowOptions) -> TextShadowOptions,
    ) -> Self {
        self.text_shadow(options(TextShadowOptions::default()).shadow)
    }

    /// Draws an outline of `color` and `width` points around the glyphs of this text.
    pub fn text_stroke(mut self, color: impl IntoProp<Color>, width: impl IntoProp<f32>) -> Self {
        self.style.stroke = Some(text_stroke_prop(color, width));

        self
    }

    /// Alias for [`text_stroke`](Self::text_stroke).
    pub fn text_outline(self, color: impl IntoProp<Color>, width: impl IntoProp<f32>) -> Self {
        self.text_stroke(color, width)
    }

    /// At most this many lines, cut with an ellipsis when there is more. 0 is no limit.
    pub fn line_limit(mut self, lines: impl IntoProp<usize>) -> Self {
        self.style.line_limit = Some(lines.into_prop());

        self
    }

    /// Where the lines are in the room of the text, when it has several.
    pub fn multiline_text_alignment(mut self, alignment: impl IntoProp<TextAlignment>) -> Self {
        self.style.alignment = Some(alignment.into_prop());

        self
    }

    /// Extra vertical space between consecutive lines, in points.
    pub fn line_spacing(mut self, spacing: impl IntoProp<f32>) -> Self {
        self.style.line_spacing = Some(spacing.into_prop());

        self
    }

    /// Explicit line box height in points, vertically centered with symmetric half-leading.
    pub fn line_height(mut self, height: impl IntoProp<f32>) -> Self {
        let height = height.into_prop();
        self.style.line_height = Some(match height.static_value() {
            Some(&value) => Prop::Value(LineHeight::Exact(value)),
            None => Prop::from_environment(move |environment| {
                LineHeight::Exact(height.get(environment))
            }),
        });

        self
    }

    /// Multiplier applied to the font's natural line height, with symmetric half-leading.
    pub fn line_height_multiple(mut self, multiple: impl IntoProp<f32>) -> Self {
        let multiple = multiple.into_prop();
        self.style.line_height = Some(match multiple.static_value() {
            Some(&value) => Prop::Value(LineHeight::Multiple(value)),
            None => Prop::from_environment(move |environment| {
                LineHeight::Multiple(multiple.get(environment))
            }),
        });

        self
    }

    /// Extra horizontal space between character clusters, in points. Positive widens, negative
    /// tightens.
    pub fn tracking(mut self, tracking: impl IntoProp<f32>) -> Self {
        self.style.tracking = Some(tracking.into_prop());

        self
    }

    /// Where an ellipsis is placed when this text exceeds its line limit or maximum height.
    pub fn truncation_mode(mut self, mode: impl IntoProp<TruncationMode>) -> Self {
        self.style.truncation_mode = Some(mode.into_prop());

        self
    }

    /// Lets the person using the app select the text, while `selectable` is true.
    ///
    /// Pressing on the text and dragging selects what the pointer goes over, even outside the text;
    /// Shift with a press moves the end of the selection of the text that has one; a double press
    /// selects a word, and a triple press the paragraph. The selection is shown behind the text and
    /// is copied with the primary modifier (Command on macOS, Control elsewhere) and C; with A
    /// instead it takes in all of the text. It is given up by a press anywhere else in the window,
    /// and when the text changes, or is no longer selectable. Inside a control, which takes the
    /// presses on its views, the text is not selectable.
    ///
    /// A view in the text is selected as one character. What is copied for one that is in the place of
    /// text ([`TextFormat::replace`]) is that text, and for any other what a screen reader says for it.
    pub fn selectable(mut self, selectable: impl IntoProp<bool>) -> Self {
        self.selectable = Some(selectable.into_prop());

        self
    }
}

impl IntoView for Text {
    fn into_view(self) -> View {
        View::new(self)
    }
}

impl BasicView for Text {}

/// What a `Text` knows, shared by its element, which draws it, and its handler, which selects in
/// it from where the dispatcher calls it, outside the tree.
pub(crate) struct TextData {
    content: String,
    /// The element that holds the views that are in it.
    views: Option<ElementId>,
    formatting: Option<Rc<RefCell<Formatting>>>,
    /// What it is laid out as, from the last arrangement, where it has views in it or a format.
    flow: Option<Flow>,
    /// Set where it is in another text, which lays it out and draws it.
    within: Option<WithinText>,
    font: Font,
    /// Glides when it is set in an animation.
    fill: Animated<ShapeStyle>,
    fonts: Option<Fonts>,
    style: TextStyle,
    /// Whether presses select in it now.
    selectable: bool,
    /// Where the pointer shape is left to the view around the text.
    style_given: bool,
    /// The anchor and the end of the selection. None when the text is not the window's selected
    /// one; equal when it is and nothing is selected.
    selection: Option<(usize, usize)>,
    dragging: bool,
    selection_fill: Color,
    /// Drawn behind it.
    highlight: Option<Color>,
    /// How wide the text was drawn last, which is what a selection of all of it is laid out in.
    width: f32,
    id: Option<ElementId>,
    slot: Option<SelectionSlot>,
    /// The layouts made lately, newest first: measuring, placing and painting ask for the same text at the
    /// same width again and again.
    layouts: LayoutCache,
    /// When redacted, the fill used to draw rounded skeleton bars instead of glyphs.
    redacted: Option<ShapeStyle>,
    /// Whether it was drawn with an ellipsis in the place of some of it.
    truncated: bool,
    whole: WholeText,
}

impl TextData {
    /// What is shown.
    fn shown(&self) -> &str {
        self.flow.as_ref().map_or(&self.content, |flow| &flow.text)
    }

    /// What it says in words, with the names of the views in it.
    fn label(&self) -> String {
        match &self.flow {
            Some(flow) => flow.label(),
            None => self.content.clone(),
        }
    }

    /// Whether it is laid out as a [`Flow`].
    fn flows(&self) -> bool {
        self.views.is_some() || self.formatting.is_some()
    }

    /// The text laid out in `width`. None when no font is registered for it.
    fn laid_out(&self, width: Option<f32>) -> Option<Rc<TextLayout>> {
        self.laid_out_as(self.flow.as_ref(), width)
    }

    /// The same, as `flow` if there is one.
    fn laid_out_as(&self, flow: Option<&Flow>, width: Option<f32>) -> Option<Rc<TextLayout>> {
        let (content, runs) = flow.map_or((self.content.as_str(), [].as_slice()), |flow| {
            (flow.text.as_str(), flow.runs.as_slice())
        });
        let fonts = self.fonts.as_ref()?;
        let font = fonts.resolve(&self.font)?;
        let width = width.filter(|width| width.is_finite());
        let size = self.font.size();
        let epoch = fonts.library().epoch();
        let key = LayoutCacheKey {
            content,
            runs,
            font,
            size: size.to_bits(),
            style: self.style.layout_key(),
            features: self.font.font_features(),
            width: width.map(f32::to_bits),
            epoch,
        };

        self.layouts.get_or_insert(key, || {
            let mut options = LayoutOptions::new(font, size);

            options.max_width = width;
            self.style.apply(&self.font, &mut options);

            fonts.library().layout_runs(content, runs, &options)
        })
    }

    /// The text of the element `id` laid out in `width` as it is now, with the views in it.
    fn laid_out_in(
        &self,
        id: ElementId,
        width: Option<f32>,
        layout: &mut Layout<'_>,
    ) -> Option<Rc<TextLayout>> {
        if !self.flows() {
            return self.laid_out_as(None, width);
        }

        let flow = Flow::of(self, id, width, layout)?;

        self.laid_out_as(Some(&flow), width)
    }

    /// The selected bytes, from the start to the end; none when nothing is selected.
    fn range(&self) -> Option<(usize, usize)> {
        let (anchor, end) = self.selection?;

        (anchor != end).then(|| (anchor.min(end), anchor.max(end)))
    }

    /// The position of the caret nearest `location`, which is in the window, when the text is in
    /// `frame`.
    fn position_at(&self, location: Point, frame: Rect) -> Option<usize> {
        let layout = self.laid_out(Some(frame.width))?;
        let local = Point::new(location.x - frame.x, location.y - frame.y);

        Some(layout.offset_at(local, frame.width, self.style.visual_alignment()))
    }

    /// The text that was `before` is `now`: what is selected stays so while the text up to its end is the
    /// same, as where more is written after it.
    fn keep_selection(&mut self, before: &str, now: &str) {
        let Some((anchor, end)) = self.selection else {
            return;
        };

        if before.get(..anchor.max(end)) != now.get(..anchor.max(end)) {
            self.clear_selection();
        }
    }

    /// The selection is given up, and the window is told it has no selected text if it was this.
    fn clear_selection(&mut self) {
        self.selection = None;
        self.dragging = false;

        if let (Some(slot), Some(id)) = (&self.slot, self.id) {
            slot.forget(id);
        }
    }
}

impl Selectable for RefCell<TextData> {
    fn selected_text(&self) -> Option<String> {
        let data = self.borrow();
        let (start, end) = data.range()?;

        match &data.flow {
            Some(flow) => Some(flow.copied(start, end)),
            None => data.content.get(start..end).map(str::to_owned),
        }
    }

    fn select_all(&self) -> bool {
        let mut data = self.borrow_mut();

        let Some(layout) = data.laid_out(Some(data.width)) else {
            return false;
        };

        let stops = layout.caret_stops();
        let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
            return false;
        };

        data.selection = Some((first.byte, last.byte));

        true
    }

    fn clear(&self) {
        let mut data = self.borrow_mut();

        data.selection = None;
        data.dragging = false;
    }
}

pub(crate) struct TextElement {
    data: Rc<RefCell<TextData>>,
    binding: EventBinding,
    /// The views in it that take presses or draw something themselves.
    shown: Vec<Shown>,
}

impl ElementKind for TextElement {
    fn name(&self) -> &'static str {
        "Text"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let data = self.data.borrow();
        let fill = data.fill.current();

        out.detail = crate::accessibility::inspect::detail_of(data.shown());
        out.property(
            "font",
            format!(
                "{} {:.1} ({:?}{})",
                data.font.family(),
                data.font.size(),
                data.font.font_weight(),
                if data.font.is_italic() { " italic" } else { "" }
            ),
        );
        out.property("alignment", format!("{:?}", data.style.alignment));
        out.property(
            "line limit",
            if data.style.line_limit == 0 {
                "none".to_owned()
            } else {
                data.style.line_limit.to_string()
            },
        );
        if data.style.tracking != 0.0 {
            out.property("tracking", format!("{:.2}", data.style.tracking));
        }
        if data.style.line_spacing != 0.0 {
            out.property("line spacing", format!("{:.1}", data.style.line_spacing));
        }
        if let Some(lh) = data.style.line_height {
            out.property("line height", format!("{lh:?}"));
        }
        if data.style.truncation_mode != TruncationMode::Tail {
            out.property("truncation", format!("{:?}", data.style.truncation_mode));
        }
        if let Some(shadow) = data.style.shadow {
            out.property(
                "text shadow",
                format!("r {:.1} ({:.1}, {:.1})", shadow.radius, shadow.x, shadow.y),
            );
            out.swatch("text shadow color", shadow.color);
        }
        if let Some(stroke) = data.style.stroke {
            out.property("text stroke", format!("{:.1}", stroke.width));
            out.swatch("text stroke color", stroke.color);
        }
        match fill {
            ShapeStyle::Color(color) => out.swatch("color", color),
            ShapeStyle::Linear(_) => out.property("color", "linear gradient"),
            ShapeStyle::Radial(_) => out.property("color", "radial gradient"),
            ShapeStyle::Elliptical(_) => out.property("color", "elliptical gradient"),
            ShapeStyle::Angular(_) => out.property("color", "angular gradient"),
            ShapeStyle::Backdrop(_) => out.property("color", "backdrop"),
        }
        if data.fill.animating() {
            out.badges.animating = true;
        }
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        let data = self.data.borrow();

        // What is around it says it.
        if let Some(within) = &data.within {
            match &within.label {
                Some(label) => {
                    info.role = crate::accessibility::AccessRole::Label;
                    info.label.clone_from(label);
                }
                None => info.hidden = true,
            }

            return;
        }

        // Icons are for the eye, and what is empty or redacted has nothing to read.
        if data.shown().is_empty()
            || data.redacted.is_some()
            || data.font.family().starts_with("elg.icons.")
        {
            info.hidden = true;

            return;
        }

        info.role = crate::accessibility::AccessRole::Label;
        info.covers = true;
        info.label = data.label();
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let data = self.data.borrow();

        // The text around it says where it is.
        if data.within.is_some() {
            return Size::new(
                proposal.width.unwrap_or_default(),
                proposal.height.unwrap_or_default(),
            );
        }

        data.laid_out_in(id, proposal.width, layout)
            .map_or_else(Size::default, |layout| layout.size())
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        self.shown.clear();

        let mut data = self.data.borrow_mut();

        if data.within.is_some() || !data.flows() {
            return;
        }

        let Some(mut flow) = Flow::of(&data, id, proposal.width, layout) else {
            return;
        };

        if let Some(text) = data.laid_out_as(Some(&flow), Some(bounds.width)) {
            self.shown = flow.place(&text, bounds, data.style.visual_alignment(), layout);
        }

        flow.name(layout);

        if data.selection.is_some() {
            let before = data.shown().to_owned();

            data.keep_selection(&before, &flow.text);
        }

        data.flow = Some(flow);
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        let layout = self.data.borrow().laid_out_in(id, proposal.width, layout)?;

        Some(if last {
            layout.last_baseline()
        } else {
            layout.first_baseline()
        })
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let frame: Rect = layout.frame_of(id);
        let mut data = self.data.borrow_mut();

        // The text around it draws it.
        if data.within.is_some() {
            return;
        }

        data.width = frame.width;

        let text = data.laid_out(Some(frame.width));

        data.truncated =
            data.redacted.is_none() && text.as_ref().is_some_and(|text| text.is_truncated());

        let (Some(fonts), Some(text)) = (&data.fonts, text) else {
            return;
        };

        let alignment = data.style.visual_alignment();

        if let Some(fill) = &data.redacted {
            paint_text_placeholder(&text, frame, alignment, fill, list);

            return;
        }

        let (looks, runs_animating) = data
            .flow
            .as_ref()
            .map_or_else(Default::default, |flow| flow.looks(&data));
        let origin = Point::new(frame.x, frame.y);
        let mut over_views: Vec<Command> = Vec::new();
        let look = TextLook {
            fill: data.fill.current(),
            runs: &looks,
            background: data.highlight,
            underline: data.style.underline.clone(),
            strikethrough: data.style.strikethrough.clone(),
            shadow: data.style.shadow,
            stroke: data.style.stroke,
        };

        list.commands.extend(run_backgrounds(
            &text,
            &look,
            origin,
            frame.width,
            alignment,
        ));

        if data.selectable
            && let Some((start, end)) = data.range()
        {
            let selection = selection_of(
                &text,
                data.shown(),
                start..end,
                data.flow.iter().flat_map(Flow::views),
                (frame.width, alignment),
            );
            let drawn = |rect: &Rect| {
                Command::Rect(RectCommand {
                    rect: rect.translated(frame.x, frame.y),
                    radii: CornerRadii::all(0.0),
                    fill: ShapeStyle::Color(data.selection_fill),
                    border: Color::CLEAR,
                    border_width: 0.0,
                })
            };

            list.commands.extend(selection.under.iter().map(drawn));
            over_views.extend(selection.over.iter().map(drawn));
        }

        list.commands.extend(run_lines(
            &text,
            &look,
            origin,
            frame.width,
            alignment,
            list.scale,
        ));

        let drawn = GlyphRun::from_layout_with(
            fonts.library(),
            &text,
            FieldKind::Multi,
            &look,
            origin,
            frame.width,
            alignment,
            list.scale,
        );

        list.commands.extend(drawn);
        list.animating |= data.fill.animating() || runs_animating;

        let texts = data
            .flow
            .as_ref()
            .map_or_else(Vec::new, |flow| flow.texts().to_vec());

        // What is not text is drawn over it, and what is on its way out where it was.
        drop(data);

        for shown in &self.shown {
            layout.paint(shown.child, list);
        }

        for text in texts {
            layout.paint_exiting(text, list);
        }

        list.commands.extend(over_views);
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let frame = layout.frame_of(id);

        for shown in self.shown.iter().rev() {
            // One whose text flows is where its text is, and not between the lines that it is on.
            let there = shown.places.is_empty()
                || shown
                    .places
                    .iter()
                    .any(|place| contains(place.translated(frame.x, frame.y), point));

            if there && layout.hit_test(shown.child, point, path) {
                return true;
            }
        }

        // Hit anywhere in its frame, as a view around it with a click is.
        contains(frame, point)
    }

    fn event_binding(&self) -> Option<EventBinding> {
        let data = self.data.borrow();

        (data.selectable || data.truncated).then(|| self.binding.clone())
    }

    fn drag_region_role(&self) -> DragRegionRole {
        // The pointer rests on text that was cut, and nothing is done with a press on it: a title moves the window.
        match self.data.borrow().selectable {
            true => DragRegionRole::Block,
            false => DragRegionRole::Pass,
        }
    }
}

/// The handler of the presses that select in a text, and of the pointer that rests on one that was cut.
struct TextSelector {
    data: Rc<RefCell<TextData>>,
    /// Where a press began that a view in the text has, such as a link.
    begun: Option<PointerEvent>,
}

impl TextSelector {
    fn press(&self, event: &PointerEvent, frame: Rect) -> EventResult {
        let (id, slot) = {
            let data = self.data.borrow();

            (data.id, data.slot.clone())
        };

        let Some(id) = id else {
            return EventResult::NONE;
        };

        {
            let mut data = self.data.borrow_mut();

            let Some(at) = data.position_at(event.location, frame) else {
                return EventResult::NONE;
            };

            data.width = frame.width;
            data.dragging = false;

            if event.click_count >= 3 {
                data.select_around(at, paragraph_around, frame.width);
            } else if event.click_count == 2 {
                data.select_around(at, word_around, frame.width);
            } else {
                let selected_here = slot.as_ref().and_then(SelectionSlot::selected) == Some(id);
                let extends = event.modifiers.shift && selected_here && data.selection.is_some();
                let anchor = match data.selection {
                    Some((anchor, _)) if extends => anchor,
                    _ => at,
                };

                data.selection = Some((anchor, at));
                data.dragging = true;
            }
        }

        if let Some(slot) = slot {
            slot.begin(id, self.data.clone());
        }

        // Taken for good: only gestures of high priority can take the press from it.
        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }

    fn follow(&self, event: &PointerEvent, frame: Rect) -> EventResult {
        let mut data = self.data.borrow_mut();

        if !data.dragging || !data.selectable {
            return EventResult::NONE;
        }

        let Some(at) = data.position_at(event.location, frame) else {
            return EventResult::NONE;
        };

        let changed = data.selection.is_some_and(|(_, end)| end != at);

        if let Some((anchor, _)) = data.selection {
            data.selection = Some((anchor, at));
        }

        EventResult {
            consumed: true,
            redraw: changed,
            cancellable: false,
        }
    }
}

impl TextData {
    /// Selects what `around` finds around the position `at`, as whole characters of the layout.
    fn select_around(&mut self, at: usize, around: fn(&str, usize) -> (usize, usize), width: f32) {
        let (begin, end) = around(self.shown(), at);

        let Some(layout) = self.laid_out(Some(width)) else {
            return;
        };

        self.selection = Some((layout.snapped(begin, false), layout.snapped(end, true)));
    }
}

/// A press on a view in the text that the pointer moves on from selects from there, and is not a press of
/// that view any more.
impl GestureRecognizer for TextSelector {
    fn observe(&mut self, event: &PointerEvent, frame: Rect) -> bool {
        match event.kind {
            PointerKind::Down => {
                let selects = event.button == PointerButton::Left
                    && event.source != PointerSource::Touch
                    && self.data.borrow().selectable;

                self.begun = selects.then_some(*event);
            }
            PointerKind::Move => {
                let far = |begun: &PointerEvent| {
                    (event.location.x - begun.location.x).hypot(event.location.y - begun.location.y)
                        >= DEFAULT_MINIMUM_DISTANCE
                };

                if let Some(begun) = self.begun.take_if(|begun| far(begun)) {
                    self.press(&begun, frame);
                    self.follow(event, frame);

                    return true;
                }
            }
            _ => self.begun = None,
        }

        false
    }

    fn reset(&mut self) {
        self.begun = None;
    }

    fn options(&self) -> GestureOptions {
        GestureOptions::default()
    }
}

impl EventHandler for TextSelector {
    fn recognizer(&mut self) -> Option<&mut dyn GestureRecognizer> {
        let selectable = self.data.borrow().selectable;

        selectable.then_some(self as &mut dyn GestureRecognizer)
    }

    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(TOOLTIP_DELAY)
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        let mut data = self.data.borrow_mut();

        match data.id {
            Some(id) if inside && data.truncated => {
                let label = data.label();

                data.whole.show(id, label);
            }
            _ => data.whole.hide(),
        }

        EventResult {
            redraw: true,
            ..EventResult::NONE
        }
    }

    fn hover_ends_on_press(&self) -> bool {
        true
    }

    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        match event.kind {
            PointerKind::Down
                if event.button == PointerButton::Left && self.data.borrow().selectable =>
            {
                // Single-finger drag over selectable text should scroll enclosing scroll views;
                // double/triple tap selects word/paragraph.
                if event.source == PointerSource::Touch && event.click_count < 2 {
                    return EventResult::NONE;
                }

                let mut result = self.press(event, frame);

                if event.source == PointerSource::Touch {
                    result.cancellable = true;
                }

                result
            }
            PointerKind::Move => self.follow(event, frame),
            PointerKind::Up | PointerKind::Cancel => {
                let mut data = self.data.borrow_mut();

                if std::mem::take(&mut data.dragging) && event.kind == PointerKind::Up {
                    return EventResult::consumed();
                }

                EventResult::NONE
            }
            _ => EventResult::NONE,
        }
    }

    fn pointer_style(&self, _: Point) -> PointerStyle {
        let data = self.data.borrow();

        if data.selectable && !data.style_given {
            PointerStyle::Text
        } else {
            PointerStyle::Automatic
        }
    }
}

/// What a change of text makes: its size may be different.
fn relayout<T: PartialEq>(slot: &mut T, value: T) -> Change {
    if *slot == value {
        Change::None
    } else {
        *slot = value;

        Change::Layout
    }
}

impl ViewNode for Text {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        crate::view::same_kind(self, other)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn is_text(&self) -> bool {
        true
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let fonts = untrack(|| context.environment().get::<FontsKey>());
        let slot = untrack(|| context.environment().get::<FocusKey>())
            .map(|focus| focus.selection().clone());
        let data = Rc::new(RefCell::new(TextData {
            content: String::new(),
            views: None,
            formatting: None,
            flow: None,
            within: None,
            font: Font::default(),
            fill: Animated::new(ShapeStyle::Color(Color::BLACK)),
            fonts,
            style: TextStyle::default(),
            selectable: false,
            style_given: false,
            selection: None,
            dragging: false,
            selection_fill: Color::BLACK,
            highlight: None,
            width: 0.0,
            id: None,
            slot,
            layouts: LayoutCache::default(),
            redacted: None,
            truncated: false,
            whole: WholeText::new(context),
        }));
        let handler: crate::events::target::HandlerRef = Rc::new(RefCell::new(TextSelector {
            data: data.clone(),
            begun: None,
        }));
        let id = context.tree().insert(TextElement {
            data: data.clone(),
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
            shown: Vec::new(),
        });

        data.borrow_mut().id = Some(id);

        if self.format.is_some() || !self.children.is_empty() {
            crate::view::update::watch_owned_children(context, id);
        }

        if !self.children.is_empty() {
            let views = self.wrapped_views().lower_owned(context);

            context.tree().attach(id, views);
            data.borrow_mut().views = Some(views);
        }

        if let Some(format) = &self.format {
            let formatting = Formatting::new(format.clone(), self.wrap(), id, context);
            let made = formatting.clone();

            context
                .tree()
                .register_sync(id, Rc::new(move || format::sync(&made)));
            data.borrow_mut().formatting = Some(formatting);
        }

        context.bind_as(
            id,
            "content",
            self.content.clone(),
            |text: &mut TextElement, content| {
                let mut data = text.data.borrow_mut();

                if data.content == content {
                    return Change::None;
                }

                // Where parts of it are shown as something else, what is selected is known once it is laid out.
                if !data.flows() {
                    let before = std::mem::take(&mut data.content);

                    data.keep_selection(&before, &content);
                }

                data.whole.changed(&content);
                data.content = content;

                // Characters cannot morph, so where they go is not glided to.
                Change::LayoutSnapping
            },
        );

        context.bind_as(
            id,
            "font",
            self.font.resolve_prop(),
            |text: &mut TextElement, font| relayout(&mut text.data.borrow_mut().font, font),
        );

        context.bind_as(
            id,
            "typography",
            self.style.resolve_prop(),
            |text: &mut TextElement, style| {
                let mut data = text.data.borrow_mut();

                if data.style == style {
                    return Change::None;
                }

                let relayout = data.style.layout_differs(&style);
                data.style = style;

                if relayout {
                    Change::Layout
                } else {
                    Change::Paint
                }
            },
        );

        context.bind_animated_as(
            id,
            "color",
            self.fill_prop(),
            |text: &mut TextElement, fill, animation| {
                let mut data = text.data.borrow_mut();

                crate::graphics::effects::glide(&mut data.fill, fill, animation)
            },
        );

        context.bind_as(
            id,
            "highlight",
            self.highlight_prop(),
            |text: &mut TextElement, highlight| {
                let mut data = text.data.borrow_mut();

                if data.highlight == highlight {
                    Change::None
                } else {
                    data.highlight = highlight;

                    Change::Paint
                }
            },
        );

        self.bind_selection(context, id);

        context.bind_as(
            id,
            "redacted",
            redaction_prop(),
            |text: &mut TextElement, redacted| {
                let mut data = text.data.borrow_mut();

                if data.redacted == redacted {
                    return Change::None;
                }

                data.redacted = redacted;

                Change::Paint
            },
        );

        id
    }

    /// Gives the text its new content, font, typography, colour, and selectability. Only changing
    /// whether selection is enabled at all rebuilds the element.
    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Text>()) else {
            return false;
        };

        if self.selectable.is_some() != old.selectable.is_some()
            || self.format.is_some() != old.format.is_some()
            || self.children.is_empty() != old.children.is_empty()
        {
            return false;
        }

        let Some((views, formatting)) =
            context
                .tree()
                .with_kind_mut(id, |element: &mut TextElement| {
                    let mut data = element.data.borrow_mut();

                    data.whole.move_to(context.environment());

                    (data.views, data.formatting.clone())
                })
        else {
            return false;
        };

        if let Some(views) = views {
            let place = context
                .tree()
                .children(id)
                .iter()
                .position(|child| *child == views);

            self.wrapped_views()
                .update_child(&old.wrapped_views(), id, views, context);

            let now = place.and_then(|place| context.tree().children(id).get(place).copied());

            context
                .tree()
                .with_kind_mut(id, |element: &mut TextElement| {
                    element.data.borrow_mut().views = now;
                });
        }

        if let (Some(format), Some(formatting)) = (&self.format, formatting) {
            formatting
                .borrow_mut()
                .replace(format.clone(), self.wrap(), context);
            context.tree().invalidate_layout(id);
        }

        let mut updated =
            context.rebind::<TextElement, String>(id, "content", self.content.clone());

        if self.font != old.font {
            updated &= context.rebind::<TextElement, Font>(id, "font", self.font.resolve_prop());
        }

        if self.style != old.style {
            updated &= context.rebind::<TextElement, TextStyle>(
                id,
                "typography",
                self.style.resolve_prop(),
            );
        }

        if self.foreground != old.foreground {
            updated &= context.rebind::<TextElement, ShapeStyle>(id, "color", self.fill_prop());
        }

        if self.highlight != old.highlight {
            updated &= context.rebind::<TextElement, Option<Color>>(
                id,
                "highlight",
                self.highlight_prop(),
            );
        }

        if let Some(own) = self
            .selectable
            .as_ref()
            .filter(|_| self.selectable != old.selectable)
        {
            updated &= context.rebind::<TextElement, bool>(id, "selectable", selectable_prop(own));
        }

        updated &=
            context.rebind::<TextElement, Option<ShapeStyle>>(id, "redacted", redaction_prop());

        updated
    }
}

/// Whether the text can be selected, where `own` says it can be.
fn selectable_prop(own: &Prop<bool>) -> Prop<bool> {
    let own = own.clone();

    Prop::from_environment(move |environment: &EnvironmentValues| {
        own.get(environment)
            && !environment.get::<DisabledKey>()
            && !environment.get::<InControlKey>()
            && !environment.get::<InTextKey>()
            && !environment.get::<RedactedKey>()
    })
}

#[crate::dot_helpers]
impl Text {
    /// The fill style: the text's own, or the environment's foreground.
    fn fill_prop(&self) -> Prop<ShapeStyle> {
        let own = self.foreground.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| match &own {
            Some(style) => style.get(environment),
            None => environment.foreground_style(),
        })
    }

    /// The highlight: the text's own, or that of the text it is in.
    fn highlight_prop(&self) -> Prop<Option<Color>> {
        let own = self.highlight.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| match &own {
            Some(color) => Some(color.get(environment)),
            None => environment.get::<HighlightKey>(),
        })
    }

    /// What has the views in this text begin with its style: they are given it by their environment.
    fn wrap(&self) -> Wrap {
        let (font, foreground, highlight, style) = (
            self.font.clone(),
            self.foreground.clone(),
            self.highlight.clone(),
            self.style.clone(),
        );

        Rc::new(move |view| {
            let mut view = view.environment::<InTextKey>(true);

            if let Some(underline) = &style.underline {
                view = view.environment::<UnderlineKey>(underline.clone());
            }

            if let Some(strikethrough) = &style.strikethrough {
                view = view.environment::<StrikethroughKey>(strikethrough.clone());
            }

            if let Some(tracking) = &style.tracking {
                view = view.environment::<TrackingKey>(tracking.clone());
            }

            if let Some(highlight) = highlight.clone() {
                view =
                    view.environment::<HighlightKey>(Prop::from_environment(move |environment| {
                        Some(highlight.get(environment))
                    }));
            }

            if let Some(foreground) = foreground.clone() {
                view = view.environment::<ForegroundStyleKey>(Prop::from_environment(
                    move |environment| Some(foreground.get(environment)),
                ));
            }

            if font != FontOverrides::default() {
                let font = font.clone();

                // The font has these in it already.
                view = view
                    .environment::<ItalicKey>(None)
                    .environment::<FontFeaturesKey>(Vec::new())
                    .environment::<FontKey>(Prop::from_environment(move |environment| {
                        font.resolve(environment)
                    }));
            }

            view
        })
    }

    /// The views in this text as one, in its style.
    fn wrapped_views(&self) -> View {
        self.wrap()(View::new(TextViews(self.children.clone())))
    }

    fn bind_selection(&self, context: &LowerContext, id: ElementId) {
        let Some(own) = self.selectable.as_ref() else {
            return;
        };

        context.bind_as(
            id,
            "selectable",
            selectable_prop(own),
            |text: &mut TextElement, selectable| {
                let mut data = text.data.borrow_mut();

                if data.selectable == selectable {
                    return Change::None;
                }

                data.selectable = selectable;

                if !selectable {
                    data.clear_selection();
                }

                Change::Paint
            },
        );

        context.bind(
            id,
            Prop::from_environment(selection_color),
            |text: &mut TextElement, color| {
                let mut data = text.data.borrow_mut();

                if data.selection_fill == color {
                    Change::None
                } else {
                    data.selection_fill = color;

                    Change::Paint
                }
            },
        );

        context.bind(
            id,
            Prop::from_environment(|environment: &EnvironmentValues| {
                environment.get::<PointerStyleGivenKey>()
            }),
            |text: &mut TextElement, given| {
                text.data.borrow_mut().style_given = given;

                Change::None
            },
        );
    }
}

/// The views in a text. What holds them is not there for the text, which sees what is inside.
struct TextViews(Vec<View>);

impl ViewNode for TextViews {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Self>())
            .is_some_and(|other| {
                self.0.len() == other.0.len()
                    && self
                        .0
                        .iter()
                        .zip(&other.0)
                        .all(|(view, other)| view.same_as(other))
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(TextViewsElement);

        crate::view::update::watch_owned_children(context, id);

        for view in &self.0 {
            let made = view.lower_owned(context);

            context.tree().attach(id, made);
        }

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Self>()) else {
            return false;
        };
        let elements = context.tree().children(id);

        if self.0.len() != old.0.len() || elements.len() != self.0.len() {
            return false;
        }

        for ((view, old), element) in self.0.iter().zip(&old.0).zip(elements) {
            view.update_child(old, id, element, context);
        }

        true
    }
}

struct TextViewsElement;

impl ElementKind for TextViewsElement {
    fn name(&self) -> &'static str {
        "TextViews"
    }

    fn flattened_by_layouts(&self) -> bool {
        true
    }
}

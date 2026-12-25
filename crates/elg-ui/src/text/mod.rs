//! The text view: a string in a font and a colour, laid out in the room it is given.

pub(crate) mod bundled;
pub(crate) mod editor;
pub(crate) mod field_state;
pub(crate) mod font;
pub(crate) mod run_style;
pub(crate) mod selection;
pub(crate) mod sources;
pub(crate) mod styled_text;
pub(crate) mod text_field;
#[allow(dead_code)]
pub(crate) mod wipe;

use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::event_element::{DisabledKey, InControlKey, PointerStyleGivenKey};
use crate::events::focus::FocusKey;
use crate::events::target::EventBinding;
use crate::events::{EventHandler, EventResult, PointerEvent, PointerKind, PointerStyle, contains};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::styles::theme::ForegroundKey;
use crate::text::font::{Font, FontKey, Fonts, FontsKey, Weight};
use crate::text::selection::{Selectable, SelectionSlot, selection_color};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animated;
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{PointerButton, PointerSource};
use elg_reactive::untrack;
use elg_render::display::{Command, GlyphRun, RectCommand};
use elg_text::{FieldKind, LayoutOptions, TextLayout, paragraph_around, word_around};
use std::cell::RefCell;
use std::rc::Rc;

pub use elg_text::TextAlignment;

/// A run of text in the font and the foreground colour of its environment, unless it is given
/// others.
#[derive(Clone, PartialEq)]
pub struct Text {
    content: Prop<String>,
    font: Option<Prop<Font>>,
    weight: Option<Prop<Weight>>,
    foreground: Option<Prop<Color>>,
    line_limit: usize,
    alignment: TextAlignment,
    selectable: Option<Prop<bool>>,
}

#[crate::dot_helpers]
impl Text {
    pub fn new(content: impl IntoProp<String>) -> Self {
        Self {
            content: content.into_prop(),
            font: None,
            weight: None,
            foreground: None,
            line_limit: 0,
            alignment: TextAlignment::Leading,
            selectable: None,
        }
    }

    /// The font of this text, whatever the environment says.
    pub fn font(mut self, font: impl IntoProp<Font>) -> Self {
        self.font = Some(font.into_prop());

        self
    }

    /// The weight of the font of this text, which keeps its size and family.
    pub fn font_weight(mut self, weight: impl IntoProp<Weight>) -> Self {
        self.weight = Some(weight.into_prop());

        self
    }

    pub fn bold(self) -> Self {
        self.font_weight(Weight::Bold)
    }

    /// The colour of this text, whatever the environment says.
    pub fn foreground_style(mut self, color: impl IntoProp<Color>) -> Self {
        self.foreground = Some(color.into_prop());

        self
    }

    /// At most this many lines, the last ending in an ellipsis when there is more. 0 is no limit.
    pub fn line_limit(mut self, lines: usize) -> Self {
        self.line_limit = lines;

        self
    }

    /// Where the lines are in the room of the text, when it has several.
    pub fn multiline_text_alignment(mut self, alignment: impl Into<TextAlignment>) -> Self {
        let alignment = alignment.into();

        self.alignment = alignment;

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

/// What a `Text` knows, shared by its element, which draws it, and its handler, which selects in
/// it from where the dispatcher calls it, outside the tree.
struct TextData {
    content: String,
    font: Font,
    /// Glides when it is set in an animation.
    color: Animated<Color>,
    fonts: Option<Fonts>,
    line_limit: usize,
    alignment: TextAlignment,
    /// Whether presses select in it now.
    selectable: bool,
    /// Where the pointer shape is left to the view around the text.
    style_given: bool,
    /// The anchor and the end of the selection. None when the text is not the window's selected
    /// one; equal when it is and nothing is selected.
    selection: Option<(usize, usize)>,
    dragging: bool,
    highlight: Color,
    /// How wide the text was drawn last, which is what a selection of all of it is laid out in.
    width: f32,
    id: Option<ElementId>,
    slot: Option<SelectionSlot>,
    /// The layouts made lately, newest first: measuring, placing and painting ask for the same text at the
    /// same width again and again.
    layouts: RefCell<Vec<KeptLayout>>,
}

/// A layout, with what it was made from.
struct KeptLayout {
    content: String,
    font: elg_text::FontId,
    size: u32,
    line_limit: usize,
    width: Option<u32>,
    /// How many faces had their data when it was made: a face that came since may change it.
    epoch: u64,
    layout: Rc<TextLayout>,
}

/// How many layouts a text keeps: the widths a parent asks it for in one frame (its smallest, its
/// ideal, what it is given) and the one it is drawn at.
const KEPT_LAYOUTS: usize = 6;

impl TextData {
    /// The text laid out in `width`. None when no font is registered for it.
    fn laid_out(&self, width: Option<f32>) -> Option<Rc<TextLayout>> {
        let fonts = self.fonts.as_ref()?;
        let font = fonts.resolve(&self.font)?;
        let width = width.filter(|width| width.is_finite());
        let size = self.font.size();
        let epoch = fonts.library().epoch();
        let key = (size.to_bits(), width.map(f32::to_bits));

        {
            let kept = self.layouts.borrow();

            if let Some(found) = kept.iter().find(|kept| {
                (kept.size, kept.width) == key
                    && kept.font == font
                    && kept.line_limit == self.line_limit
                    && kept.epoch == epoch
                    && kept.content == self.content
            }) {
                return Some(found.layout.clone());
            }
        }

        let mut options = LayoutOptions::new(font, size);

        options.max_width = width;
        options.line_limit = (self.line_limit > 0).then_some(self.line_limit);

        let layout = Rc::new(fonts.library().layout(&self.content, &options)?);
        let mut kept = self.layouts.borrow_mut();

        kept.insert(
            0,
            KeptLayout {
                content: self.content.clone(),
                font,
                size: key.0,
                line_limit: self.line_limit,
                width: key.1,
                epoch,
                layout: layout.clone(),
            },
        );
        kept.truncate(KEPT_LAYOUTS);

        Some(layout)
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

        Some(layout.offset_at(local, frame.width, self.alignment))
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

        data.content.get(start..end).map(str::to_owned)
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

struct TextElement {
    data: Rc<RefCell<TextData>>,
    binding: EventBinding,
}

impl ElementKind for TextElement {
    fn name(&self) -> &'static str {
        "Text"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let data = self.data.borrow();
        let color = data.color.current();

        out.detail = crate::accessibility::inspect::detail_of(&data.content);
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
        out.property("alignment", format!("{:?}", data.alignment));
        out.property(
            "line limit",
            if data.line_limit == 0 {
                "none".to_owned()
            } else {
                data.line_limit.to_string()
            },
        );
        out.swatch("color", color);
        if data.color.animating() {
            out.badges.animating = true;
        }
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        let data = self.data.borrow();

        // Icons are for the eye, and what is empty has nothing to read.
        if data.content.is_empty() || data.font.family().starts_with("elg.icons.") {
            info.hidden = true;

            return;
        }

        info.role = crate::accessibility::AccessRole::Label;
        info.label = data.content.clone();
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        self.data
            .borrow()
            .laid_out(proposal.width)
            .map_or_else(Size::default, |layout| layout.size())
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let frame: Rect = layout.frame_of(id);
        let mut data = self.data.borrow_mut();

        data.width = frame.width;

        let (Some(fonts), Some(text)) = (&data.fonts, data.laid_out(Some(frame.width))) else {
            return;
        };

        if data.selectable
            && let Some((start, end)) = data.range()
        {
            let rects = text.selection_rects(
                start,
                end,
                &data.content,
                frame.width,
                data.alignment,
                data.font.size(),
            );

            for rect in rects {
                list.commands.push(Command::Rect(RectCommand {
                    rect: Rect::new(frame.x + rect.x, frame.y + rect.y, rect.width, rect.height),
                    radii: CornerRadii::all(0.0),
                    fill: ShapeStyle::Color(data.highlight),
                    border: Color::new(0.0, 0.0, 0.0, 0.0),
                    border_width: 0.0,
                }));
            }
        }

        let drawn = GlyphRun::from_layout(
            fonts.library(),
            &text,
            FieldKind::Multi,
            data.font.size(),
            data.color.current(),
            Point::new(frame.x, frame.y),
            frame.width,
            data.alignment,
            list.scale,
        );

        list.commands.extend(drawn);
        list.animating |= data.color.animating();
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _path: &mut Vec<ElementId>,
    ) -> bool {
        // Hit anywhere in its frame, as a view around it with a click is.
        contains(layout.frame_of(id), point)
    }

    fn event_binding(&self) -> Option<EventBinding> {
        self.data.borrow().selectable.then(|| self.binding.clone())
    }
}

/// The handler of the presses that select in a text.
struct TextSelector {
    data: Rc<RefCell<TextData>>,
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
        let (begin, end) = around(&self.content, at);

        let Some(layout) = self.laid_out(Some(width)) else {
            return;
        };

        self.selection = Some((layout.snapped(begin, false), layout.snapped(end, true)));
    }
}

impl EventHandler for TextSelector {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        match event.kind {
            PointerKind::Down if event.button == PointerButton::Left => {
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
            font: Font::default(),
            color: Animated::new(Color::BLACK),
            fonts,
            line_limit: self.line_limit,
            alignment: self.alignment,
            selectable: false,
            style_given: false,
            selection: None,
            dragging: false,
            highlight: Color::BLACK,
            width: 0.0,
            id: None,
            slot,
            layouts: RefCell::new(Vec::new()),
        }));
        let handler: crate::events::target::HandlerRef =
            Rc::new(RefCell::new(TextSelector { data: data.clone() }));
        let id = context.tree().insert(TextElement {
            data: data.clone(),
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
        });

        data.borrow_mut().id = Some(id);

        context.bind_as(
            id,
            "content",
            self.content.clone(),
            |text: &mut TextElement, content| {
                let mut data = text.data.borrow_mut();

                if data.content == content {
                    return Change::None;
                }

                data.content = content;
                data.clear_selection();

                // Characters cannot morph, so where they go is not glided to.
                Change::LayoutSnapping
            },
        );

        context.bind_as(
            id,
            "font",
            self.font_prop(),
            |text: &mut TextElement, font| relayout(&mut text.data.borrow_mut().font, font),
        );

        context.bind_animated_as(
            id,
            "color",
            self.color_prop(),
            |text: &mut TextElement, color, animation| {
                let mut data = text.data.borrow_mut();

                crate::graphics::effects::glide(&mut data.color, color, animation)
            },
        );

        self.bind_selection(context, id);

        id
    }

    /// Gives the text its new content, font, colour and selectability. What is not bound (the limit of lines, the
    /// alignment, whether it can be selected at all) has to be the same, or the text is made again.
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

        if self.line_limit != old.line_limit
            || self.alignment != old.alignment
            || self.selectable.is_some() != old.selectable.is_some()
        {
            return false;
        }

        let mut updated =
            context.rebind::<TextElement, String>(id, "content", self.content.clone());

        if self.font != old.font || self.weight != old.weight {
            updated &= context.rebind::<TextElement, Font>(id, "font", self.font_prop());
        }

        if self.foreground != old.foreground {
            updated &= context.rebind::<TextElement, Color>(id, "color", self.color_prop());
        }

        if let Some(own) = self
            .selectable
            .as_ref()
            .filter(|_| self.selectable != old.selectable)
        {
            updated &= context.rebind::<TextElement, bool>(id, "selectable", selectable_prop(own));
        }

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
    })
}

#[crate::dot_helpers]
impl Text {
    /// Ties what makes the text selectable, and how a selection looks, to the environment.
    /// The font: the text's own, or the environment's, of the text's own weight.
    fn font_prop(&self) -> Prop<Font> {
        let (own_font, weight) = (self.font.clone(), self.weight.clone());

        Prop::from_environment(move |environment: &EnvironmentValues| {
            let mut font = match &own_font {
                Some(font) => font.get(environment),
                None => environment.get::<FontKey>(),
            };

            if let Some(weight) = &weight {
                font = font.weight(weight.get(environment));
            }

            font
        })
    }

    /// The colour: the text's own, or the environment's foreground.
    fn color_prop(&self) -> Prop<Color> {
        let own_color = self.foreground.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| match &own_color {
            Some(color) => color.get(environment),
            None => environment.get::<ForegroundKey>(),
        })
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

                if data.highlight == color {
                    Change::None
                } else {
                    data.highlight = color;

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

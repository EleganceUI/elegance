//! The calendar of a date picker: a month of days, the buttons to other months, and the keys that move among the days.

use crate::accessibility::{
    AccessRole, AccessibilityInfo, AccessibilitySpec, access_id, with_accessibility,
};
use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle};
use crate::controls::control::length_here;
use crate::controls::date_picker::DatePickerConfiguration;
use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::environment::system::LayoutDirectionKey;
use crate::events::event_element::{DisabledKey, handler_ref};
use crate::events::focus::{FocusKey, FocusManager};
use crate::events::target::EventBinding;
use crate::events::{EventHandler, EventResult, KeyEvent, KeyKind};
use crate::ext::{EventExt, LayoutExt, StyleExt, TextExt};
use crate::graphics::image::Image;
use crate::graphics::paint::DisplayList;
use crate::graphics::shapes::Shape;
use crate::layout::Layout;
use crate::layout::frame::Length;
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::Text;
use crate::text::font::{Font, Weight};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::update::watch_owned_children;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::Date;
use elg_geometry::{Point, ProposedSize, Rect, Size, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{State, effect, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The days that a calendar shows, whatever the month: the six weeks that the longest needs, so that it stays as high as
/// it is.
const DAYS: usize = 6 * 7;

/// `Wednesday, 30 December 2026`, for a screen reader.
fn long_text(date: Date) -> String {
    format!(
        "{}, {} {} {}",
        date.weekday().name(),
        date.day(),
        date.month_name(),
        date.year()
    )
}

/// The calendar of a picker, whose state is made where it is mounted: a popover makes its content each time it opens.
pub(super) struct CalendarNode {
    pub(super) picker: DatePickerConfiguration,
    /// It has the keyboard as it appears.
    pub(super) takes_focus: bool,
}

impl ViewNode for CalendarNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        Calendar::new(self.picker.clone(), context.environment())
            .view(self.takes_focus)
            .lower(context)
    }
}

/// A calendar while it is shown.
#[derive(Clone)]
struct Calendar {
    picker: DatePickerConfiguration,
    /// The day that the keys are at. The month that is shown is the one it is in.
    current: State<Date>,
    /// The day it was when the calendar appeared.
    today: Date,
    environment: EnvironmentValues,
}

impl Calendar {
    fn new(picker: DatePickerConfiguration, environment: &EnvironmentValues) -> Self {
        let today = Date::today();
        let chosen = untrack(|| picker.date());
        let start = untrack(|| picker.settings().range.nearest(chosen.unwrap_or(today)));
        let current = State::new(start);
        let (follows, last) = (picker.clone(), Cell::new(chosen));

        // What an app chooses is shown, and the month that the user went to stays when anything else changes.
        effect(move || {
            let chosen = follows.date();

            if last.replace(chosen) != chosen
                && let Some(chosen) = chosen
            {
                current.set(chosen);
            }
        });

        Self {
            picker,
            current,
            today,
            environment: environment.clone(),
        }
    }

    /// The first day that is shown. A tracked read.
    fn first(&self) -> Date {
        self.current
            .get()
            .start_of_month()
            .start_of_week(self.picker.first_weekday())
    }

    /// The month that is shown, and its year. A tracked read.
    fn title(&self) -> String {
        let current = self.current.get();

        format!("{} {}", current.month_name(), current.year())
    }

    /// Goes to a day, or to the nearest that can be chosen.
    fn go(&self, date: Date) {
        let nearest = untrack(|| self.picker.settings().range.nearest(date));

        self.current.set(nearest);
    }

    /// Whether there is a day to choose in the month that is `months` from the one shown. A tracked read.
    fn has_month(&self, months: i32) -> bool {
        let (first, last) = self.picker.settings().range.ends();
        let shown = self.current.get().start_of_month();
        let month = shown.add_months(months);

        // At the ends of the calendar, there is no month further on.
        month != shown && month <= last && month.add_months(1) > first
    }

    /// Handles a key, and says whether it did.
    fn key(&self, event: &KeyEvent) -> bool {
        let modifiers = event.modifiers;

        if event.kind != KeyKind::Down || modifiers.control || modifiers.alt || modifiers.super_key
        {
            return false;
        }

        let current = self.current.peek();
        let is_rtl = untrack(|| self.environment.get::<LayoutDirectionKey>()).is_rtl();
        let months = if modifiers.shift { 12 } else { 1 };
        let week = || current.start_of_week(untrack(|| self.picker.first_weekday()));

        let next = match event.key {
            Key::Left => current.add_days(if is_rtl { 1 } else { -1 }),
            Key::Right => current.add_days(if is_rtl { -1 } else { 1 }),
            Key::Up => current.add_days(-7),
            Key::Down => current.add_days(7),
            Key::PageUp => current.add_months(-months),
            Key::PageDown => current.add_months(months),
            Key::Home => week(),
            Key::End => week().add_days(6),
            Key::Enter | Key::Space => {
                self.picker.select(Some(current));

                return true;
            }
            _ => return false,
        };

        self.go(next);

        true
    }

    fn view(&self, takes_focus: bool) -> View {
        let spacing = length_here("classic.spacing.date_picker.days");

        VStack::new()
            .spacing(spacing * 2.0)
            .child(self.header())
            .child(self.weekdays(spacing))
            .child(self.days(spacing, takes_focus))
            .into_view()
            .frame_with(|o| o.width(calendar_width()).height(Length::Ideal))
    }

    /// The month, and the buttons to others.
    fn header(&self) -> View {
        let title = self.clone();
        let step = |label: &str, months: i32, (icon, mirrored): (&'static str, &'static str)| {
            let (go, has) = (self.clone(), self.clone());
            let icon = Prop::from_environment(move |environment: &EnvironmentValues| {
                if environment.get::<LayoutDirectionKey>().is_rtl() {
                    mirrored.to_owned()
                } else {
                    icon.to_owned()
                }
            });

            let button = Button::new(
                Image::system(icon)
                    .into_view()
                    .font(Font::platform(12.0, Weight::Bold)),
                move || go.go(go.current.peek().add_months(months)),
            )
            .style(StepButtonStyle)
            .disabled(Prop::from_fn(move || !has.has_month(months)));

            with_accessibility(
                button,
                AccessibilitySpec {
                    label: Some(Prop::Value(label.to_owned())),
                    ..AccessibilitySpec::default()
                },
            )
        };
        let left = ("phosphor.caret-left", "phosphor.caret-right");
        let far_left = ("phosphor.caret-double-left", "phosphor.caret-double-right");
        let mirror = |(icon, mirrored)| (mirrored, icon);

        HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(0.0)
            .child(
                Text::new(Prop::from_fn(move || title.title()))
                    .into_view()
                    .font(day_font(Weight::Semibold))
                    .foreground_style(ThemeColor::Primary)
                    .padding_with(|o| o.leading(8.0)),
            )
            .child(Spacer::new())
            .child(step("Previous year", -12, far_left))
            .child(step("Previous month", -1, left))
            .child(step("Next month", 1, mirror(left)))
            .child(step("Next year", 12, mirror(far_left)))
            .into_view()
    }

    /// The first letters of the days of the week.
    fn weekdays(&self, spacing: f32) -> View {
        let size = length_here("classic.size.date_picker.day");
        let names = (0..7).map(|index| {
            let picker = self.picker.clone();

            Text::new(Prop::from_fn(move || {
                picker.first_weekday().add_days(index).name()[..2].to_owned()
            }))
            .into_view()
            .font(Font::platform(11.0, Weight::Medium))
            .foreground_style(ThemeColor::Secondary)
            .frame(size, 16.0)
        });
        let names = HStack::new().spacing(spacing).children(names);

        // Each day says its own to a screen reader.
        with_accessibility(
            names.into_view(),
            AccessibilitySpec {
                hidden: Some(true),
                ..AccessibilitySpec::default()
            },
        )
    }

    fn days(&self, spacing: f32, takes_focus: bool) -> View {
        let shows_current = State::new(false);
        let elements: DayElements = Rc::new(RefCell::new(vec![None; DAYS]));
        let weeks = (0..DAYS).step_by(7).map(|first| {
            let days = (first..first + 7).map(|index| self.day(index, shows_current, &elements));

            HStack::new().spacing(spacing).children(days)
        });

        View::new(DaysNode {
            content: VStack::new().spacing(spacing).children(weeks).into_view(),
            calendar: self.clone(),
            elements,
            shows_current,
            takes_focus,
        })
    }

    /// The day that is `index` days after the first one shown.
    fn day(&self, index: usize, shows_current: State<bool>, elements: &DayElements) -> View {
        let calendar = self.clone();
        let date = move || calendar.first().add_days(index as i32);
        let (choose, offered, chosen) = (
            self.picker.clone(),
            self.picker.clone(),
            self.picker.clone(),
        );
        let (of_text, of_choose, of_offered, of_chosen, of_label) = (
            date.clone(),
            date.clone(),
            date.clone(),
            date.clone(),
            date.clone(),
        );
        let is_chosen: Rc<dyn Fn() -> bool> = Rc::new(move || chosen.date() == Some(of_chosen()));
        let current = self.current;
        let style = DayStyle {
            is_chosen: is_chosen.clone(),
            is_today: {
                let (date, today) = (date.clone(), self.today);

                Rc::new(move || date() == today)
            },
            is_in_month: {
                let date = date.clone();

                Rc::new(move || date().month() == current.get().month())
            },
            is_current: Rc::new(move || shows_current.get() && date() == current.get()),
        };
        let button = View::new(DayNode {
            button: Button::new(
                Text::new(Prop::from_fn(move || of_text().day().to_string())),
                move || choose.select(Some(untrack(&of_choose))),
            )
            .style(style)
            .into_view(),
            index,
            elements: elements.clone(),
        })
        .disabled(Prop::from_fn(move || !offered.offers(of_offered())))
        .focusable(false);

        with_accessibility(
            button,
            AccessibilitySpec {
                role: Some(AccessRole::ListBoxOption),
                label: Some(Prop::from_fn(move || long_text(of_label()))),
                selected: Some(is_chosen),
                ..AccessibilitySpec::default()
            },
        )
    }
}

/// The elements of the days, in their order.
type DayElements = Rc<RefCell<Vec<Option<ElementId>>>>;

/// The button of a day, which notes the element that it becomes for [`DaysElement`].
struct DayNode {
    button: View,
    index: usize,
    elements: DayElements,
}

impl ViewNode for DayNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = self.button.lower(context);

        self.elements.borrow_mut()[self.index] = Some(id);

        id
    }
}

/// The days of a calendar as one stop of the keyboard, whose keys move among them.
struct DaysNode {
    content: View,
    calendar: Calendar,
    elements: DayElements,
    /// Whether the day that the keys are at is marked.
    shows_current: State<bool>,
    takes_focus: bool,
}

impl ViewNode for DaysNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let focus = untrack(|| context.environment().get::<FocusKey>());
        let id = context.tree().insert(DaysElement {
            calendar: self.calendar.clone(),
            elements: self.elements.clone(),
            binding: EventBinding {
                handler: handler_ref(DaysHandler {
                    calendar: self.calendar.clone(),
                    shows_current: self.shows_current,
                    focus: focus.clone(),
                }),
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
        });

        watch_owned_children(context, id);
        context.bind_as(
            id,
            "enabled",
            Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
            |element: &mut DaysElement, enabled| {
                element.binding.enabled = enabled;

                Change::None
            },
        );

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        if self.takes_focus
            && let Some(focus) = focus
        {
            // With the mark only if focus was shown before, as after a key opened the popover that this is in.
            let is_shown = focus.ring_visible();

            effect(move || {
                focus.focus(Some(id), is_shown, false);
            });
        }

        id
    }
}

struct DaysHandler {
    calendar: Calendar,
    shows_current: State<bool>,
    focus: Option<FocusManager>,
}

impl EventHandler for DaysHandler {
    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if !self.calendar.key(event) {
            return EventResult::NONE;
        }

        self.shows_current.set(true);

        EventResult::consumed()
    }

    fn focusable(&self) -> bool {
        untrack(|| self.calendar.picker.is_enabled())
    }

    /// Like a focus ring: the day is marked for the keyboard, and not for clicks.
    fn focus(&mut self, focused: bool) -> EventResult {
        let is_visible = self.focus.as_ref().is_some_and(FocusManager::ring_visible);

        self.shows_current.set(focused && is_visible);

        EventResult::NONE
    }
}

/// A list of choices to a screen reader, which hears the day that the keys are at.
struct DaysElement {
    calendar: Calendar,
    elements: DayElements,
    binding: EventBinding,
}

impl ElementKind for DaysElement {
    fn name(&self) -> &'static str {
        "Calendar"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn accessibility(&self, info: &mut AccessibilityInfo) {
        untrack(|| {
            let calendar = &self.calendar;
            let index = calendar.current.get().days_since(calendar.first());
            let elements = self.elements.borrow();

            info.role = AccessRole::ListBox;
            info.label = calendar.title();
            info.disabled = !calendar.picker.is_enabled();
            info.can_focus = !info.disabled;
            info.active_descendant = elements
                .get(index as usize)
                .copied()
                .flatten()
                .map(access_id);
        });
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        layout
            .children(id)
            .first()
            .map_or(Size::default(), |content| {
                layout.size_that_fits(*content, proposal)
            })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = layout.children(id).first().copied() {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(content) = layout.children(id).first().copied() {
            layout.paint(content, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        layout
            .children(id)
            .first()
            .copied()
            .is_some_and(|content| layout.hit_test(content, point, path))
    }
}

/// As wide as the seven days of a week.
pub(super) fn calendar_width() -> f32 {
    length_here("classic.size.date_picker.day") * 7.0
        + length_here("classic.spacing.date_picker.days") * 6.0
}

pub(super) fn day_font(weight: Weight) -> Prop<Font> {
    Prop::from_environment(move |environment: &EnvironmentValues| {
        Font::platform(
            environment.token_font_size("classic.font.date_picker.day.size"),
            weight,
        )
    })
}

/// What is behind a button while the pointer is over it, or presses it.
fn hover_fill(button: &ButtonConfiguration, environment: &EnvironmentValues) -> Color {
    let outline = environment.color(ThemeColor::Outline);

    if !button.is_enabled() {
        Color::CLEAR
    } else if button.is_pressed() {
        outline
    } else if button.is_hovered() {
        outline.with_opacity(0.5)
    } else {
        Color::CLEAR
    }
}

/// An arrow to another month.
struct StepButtonStyle;

impl ButtonStyle for StepButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, hovered) = (button.clone(), button.clone());
        let color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if state.is_enabled() {
                ThemeColor::Secondary
            } else {
                ThemeColor::Tertiary
            })
        });

        button
            .label()
            .foreground_style(color)
            .frame(26.0, 26.0)
            .background_in(
                Prop::from_environment(move |environment: &EnvironmentValues| {
                    ShapeStyle::Color(hover_fill(&hovered, environment))
                }),
                Shape::rounded_rectangle(length_here("classic.radius.date_picker.day")),
            )
    }
}

/// A day: filled while it is chosen, in the tint where it is today, and faint outside of the month.
struct DayStyle {
    is_chosen: Rc<dyn Fn() -> bool>,
    is_today: Rc<dyn Fn() -> bool>,
    is_in_month: Rc<dyn Fn() -> bool>,
    /// The keys are at it.
    is_current: Rc<dyn Fn() -> bool>,
}

impl ButtonStyle for DayStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let size = length_here("classic.size.date_picker.day");
        let radius = length_here("classic.radius.date_picker.day");
        let is_today = self.is_today.clone();
        let font = Prop::from_environment(move |environment: &EnvironmentValues| {
            Font::platform(
                environment.token_font_size("classic.font.date_picker.day.size"),
                if is_today() {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
            )
        });
        let state = button.clone();
        let (is_chosen, is_today, is_in_month) = (
            self.is_chosen.clone(),
            self.is_today.clone(),
            self.is_in_month.clone(),
        );
        let color = Prop::from_environment(move |environment: &EnvironmentValues| {
            if is_chosen() {
                environment.color(ThemeColor::OnAccent)
            } else if !state.is_enabled() || !is_in_month() {
                environment.color(ThemeColor::Tertiary)
            } else if is_today() {
                environment.get::<TintKey>()
            } else {
                environment.color(ThemeColor::Primary)
            }
        });
        let (state, is_chosen) = (button.clone(), self.is_chosen.clone());
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if !is_chosen() {
                hover_fill(&state, environment)
            } else if state.is_enabled() {
                environment.get::<TintKey>()
            } else {
                environment.color(ThemeColor::Tertiary)
            })
        });
        let (is_chosen, is_current) = (self.is_chosen.clone(), self.is_current.clone());
        let ring = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if !is_current() {
                Color::CLEAR
            } else if is_chosen() {
                environment.color(ThemeColor::OnAccent)
            } else {
                environment.get::<TintKey>()
            })
        });

        button
            .label()
            .font(font)
            .foreground_style(color)
            .frame(size, size)
            .background_in(fill, Shape::rounded_rectangle(radius))
            .overlay(
                Shape::rounded_rectangle((radius - 2.0).max(0.0))
                    .stroke_border(ring, 1.5)
                    .padding(2.0),
            )
    }
}

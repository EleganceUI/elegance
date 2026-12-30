//! Choosing a day or a range of days: a button with them on it that opens a calendar, or the calendar itself.

use crate::controls::button::{BorderedButtonStyle, Button, IntoLabel, PlainButtonStyle};
use crate::controls::calendar::{CalendarNode, calendar_width, day_font};
use crate::controls::control::{IntoBinding, enabled_cursor, enabled_foreground};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::event_element::DisabledKey;
use crate::ext::{BasicView, EventExt, LayoutExt, OverlayExt, TextExt};
use crate::floating::{FloatingAlignment, FloatingEdge};
use crate::graphics::image::Image;
use crate::layout::frame::Length;
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::theme::TintKey;
use crate::text::Text;
use crate::text::font::{Font, Weight};
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::{Date, Weekday};
use elg_geometry::{HorizontalAlignment, VerticalAlignment};
use elg_reactive::{Binding, Computed, State, untrack};
use std::cell::RefCell;
use std::ops::{
    Bound, Range, RangeBounds, RangeFrom, RangeFull, RangeInclusive, RangeTo, RangeToInclusive,
};
use std::rc::Rc;

/// What a [`DatePicker`] can edit: a [`Date`], or an `Option` of one, which can be cleared.
pub trait DateValue: Clone + 'static {
    /// Whether there can be no day.
    const IS_OPTIONAL: bool;

    fn date(&self) -> Option<Date>;

    /// What holds this day, if it can.
    fn from_date(date: Option<Date>) -> Option<Self>;
}

impl DateValue for Date {
    const IS_OPTIONAL: bool = false;

    fn date(&self) -> Option<Date> {
        Some(*self)
    }

    fn from_date(date: Option<Date>) -> Option<Self> {
        date
    }
}

impl DateValue for Option<Date> {
    const IS_OPTIONAL: bool = true;

    fn date(&self) -> Option<Date> {
        *self
    }

    fn from_date(date: Option<Date>) -> Option<Self> {
        Some(date)
    }
}

/// What a [`DateRangePicker`] can edit: the first and the last day as a `RangeInclusive` or a pair, or an `Option` of them,
/// which can be cleared.
pub trait DateRange: Clone + 'static {
    /// Whether there can be no days.
    const IS_OPTIONAL: bool;

    /// The first and the last day.
    fn ends(&self) -> Option<(Date, Date)>;

    /// What holds these days, if it can.
    fn from_ends(ends: Option<(Date, Date)>) -> Option<Self>;
}

impl DateRange for RangeInclusive<Date> {
    const IS_OPTIONAL: bool = false;

    fn ends(&self) -> Option<(Date, Date)> {
        Some((*self.start(), *self.end()))
    }

    fn from_ends(ends: Option<(Date, Date)>) -> Option<Self> {
        ends.map(|(first, last)| first..=last)
    }
}

impl DateRange for (Date, Date) {
    const IS_OPTIONAL: bool = false;

    fn ends(&self) -> Option<(Date, Date)> {
        Some(*self)
    }

    fn from_ends(ends: Option<(Date, Date)>) -> Option<Self> {
        ends
    }
}

impl<R: DateRange> DateRange for Option<R> {
    const IS_OPTIONAL: bool = true;

    fn ends(&self) -> Option<(Date, Date)> {
        self.as_ref().and_then(R::ends)
    }

    fn from_ends(ends: Option<(Date, Date)>) -> Option<Self> {
        Some(R::from_ends(ends))
    }
}

/// A binding whose type is not known any more, of the first and the last day.
trait Days {
    fn read(&self) -> Option<(Date, Date)>;
    fn write(&self, days: Option<(Date, Date)>);
}

struct OneDay<T: 'static>(Binding<T>);

impl<T: DateValue> Days for OneDay<T> {
    fn read(&self) -> Option<(Date, Date)> {
        self.0.get().date().map(|date| (date, date))
    }

    fn write(&self, days: Option<(Date, Date)>) {
        if let Some(value) = T::from_date(days.map(|(first, _)| first)) {
            self.0.set(value);
        }
    }
}

struct RangeOfDays<R: 'static>(Binding<R>);

impl<R: DateRange> Days for RangeOfDays<R> {
    fn read(&self) -> Option<(Date, Date)> {
        // One that ends before it begins has no days.
        self.0.get().ends().filter(|(first, last)| first <= last)
    }

    fn write(&self, days: Option<(Date, Date)>) {
        if let Some(value) = R::from_ends(days) {
            self.0.set(value);
        }
    }
}

/// The days that a control edits.
#[derive(Clone)]
struct DateSelection {
    days: Rc<dyn Days>,
    is_optional: bool,
    is_range: bool,
}

/// The day that a control edits, whether there can be none or not.
#[derive(Clone)]
pub struct DateBinding(DateSelection);

impl DateBinding {
    fn new<T: DateValue>(binding: Binding<T>) -> Self {
        Self(DateSelection {
            days: Rc::new(OneDay(binding)),
            is_optional: T::IS_OPTIONAL,
            is_range: false,
        })
    }
}

/// The first and the last day that a control edits, whether there can be none or not.
#[derive(Clone)]
pub struct DateRangeBinding(DateSelection);

impl DateRangeBinding {
    fn new<R: DateRange>(binding: Binding<R>) -> Self {
        Self(DateSelection {
            days: Rc::new(RangeOfDays(binding)),
            is_optional: R::IS_OPTIONAL,
            is_range: true,
        })
    }
}

/// What a [`DatePicker`] takes: a state or a binding of a [`Date`] or an `Option<Date>`, or a computed one or a closure,
/// which it only shows.
pub trait IntoDateBinding {
    fn into_date_binding(self) -> DateBinding;
}

/// What a [`DateRangePicker`] takes: a state or a binding of a [`DateRange`], such as `State<Option<RangeInclusive<Date>>>`,
/// or a computed one or a closure, which it only shows.
pub trait IntoDateRangeBinding {
    fn into_date_range_binding(self) -> DateRangeBinding;
}

macro_rules! date_bindings {
    ($($holder:ident: $($bound:ident)*),*) => {$(
        impl<T: DateValue + $($bound)*> IntoDateBinding for $holder<T> {
            fn into_date_binding(self) -> DateBinding {
                DateBinding::new(IntoBinding::<T>::into_binding(self))
            }
        }

        impl<R: DateRange + $($bound)*> IntoDateRangeBinding for $holder<R> {
            fn into_date_range_binding(self) -> DateRangeBinding {
                DateRangeBinding::new(IntoBinding::<R>::into_binding(self))
            }
        }
    )*};
}

date_bindings!(State: PartialEq, Binding:, Computed:);

impl<T: DateValue, F: Fn() -> T + 'static> IntoDateBinding for F {
    fn into_date_binding(self) -> DateBinding {
        DateBinding::new(self.into_binding())
    }
}

impl<R: DateRange, F: Fn() -> R + 'static> IntoDateRangeBinding for F {
    fn into_date_range_binding(self) -> DateRangeBinding {
        DateRangeBinding::new(self.into_binding())
    }
}

/// The days that can be chosen, from the first to the last.
#[derive(Clone)]
pub struct DateBounds(Rc<dyn Fn() -> (Date, Date)>);

impl DateBounds {
    /// The first is after the last where the range has no days.
    fn ends_of(range: &impl RangeBounds<Date>) -> (Date, Date) {
        // There is no day beyond those that the range leaves out.
        if range.start_bound() == Bound::Excluded(&Date::MAX)
            || range.end_bound() == Bound::Excluded(&Date::MIN)
        {
            return (Date::MAX, Date::MIN);
        }

        let first = match range.start_bound() {
            Bound::Included(date) => *date,
            Bound::Excluded(date) => date.add_days(1),
            Bound::Unbounded => Date::MIN,
        };
        let last = match range.end_bound() {
            Bound::Included(date) => *date,
            Bound::Excluded(date) => date.add_days(-1),
            Bound::Unbounded => Date::MAX,
        };

        (first, last)
    }

    /// The first and the last. A tracked read.
    pub(super) fn ends(&self) -> (Date, Date) {
        (self.0)()
    }

    pub(super) fn contains(&self, date: Date) -> bool {
        let (first, last) = self.ends();

        (first..=last).contains(&date)
    }

    /// Whether no day can be chosen. A tracked read.
    pub(super) fn is_empty(&self) -> bool {
        let (first, last) = self.ends();

        first > last
    }

    /// The day that can be chosen which is the nearest to `date`, and `date` where none can. A tracked read.
    pub(super) fn nearest(&self, date: Date) -> Date {
        let (first, last) = self.ends();

        if first > last {
            date
        } else {
            date.clamp(first, last)
        }
    }
}

/// What can say which days a [`DatePicker`] or a [`DateRangePicker`] offers: a range of dates such as `today..`, or a closure that returns one and
/// follows the state it reads.
pub trait IntoDateBounds {
    fn into_date_bounds(self) -> DateBounds;
}

macro_rules! date_bounds {
    ($($range:ty),* $(,)?) => {$(
        impl IntoDateBounds for $range {
            fn into_date_bounds(self) -> DateBounds {
                let ends = DateBounds::ends_of(&self);

                DateBounds(Rc::new(move || ends))
            }
        }
    )*};
}

date_bounds!(
    Range<Date>,
    RangeFrom<Date>,
    RangeFull,
    RangeInclusive<Date>,
    RangeTo<Date>,
    RangeToInclusive<Date>,
);

impl<R: RangeBounds<Date>, F: Fn() -> R + 'static> IntoDateBounds for F {
    fn into_date_bounds(self) -> DateBounds {
        DateBounds(Rc::new(move || DateBounds::ends_of(&self())))
    }
}

/// What an app says about a date picker, but for its label and style.
#[derive(Clone)]
pub(super) struct DatePickerSettings {
    selection: DateSelection,
    pub(super) range: DateBounds,
    first_weekday: Weekday,
    /// Of the first and the last day.
    format: Rc<dyn Fn(Date, Date) -> String>,
    placeholder: Prop<String>,
}

impl DatePickerSettings {
    fn new(
        selection: DateSelection,
        format: impl Fn(Date, Date) -> String + 'static,
        placeholder: &str,
    ) -> Self {
        Self {
            selection,
            range: (..).into_date_bounds(),
            first_weekday: Weekday::Monday,
            format: Rc::new(format),
            placeholder: Prop::Value(placeholder.to_owned()),
        }
    }
}

struct DatePickerShared {
    settings: RefCell<DatePickerSettings>,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
    label_slot: Option<ViewSlot>,
}

/// What a [`DatePickerStyle`] draws a [`DatePicker`] or a [`DateRangePicker`] from.
#[derive(Clone)]
pub struct DatePickerConfiguration {
    shared: Rc<DatePickerShared>,
    open: State<bool>,
}

impl DatePickerConfiguration {
    /// The settings as they are now. A tracked read.
    pub(super) fn settings(&self) -> DatePickerSettings {
        self.shared.version.get();

        self.shared.settings.borrow().clone()
    }

    /// What the day is for, if it says so.
    pub fn label(&self) -> Option<View> {
        self.shared.label_slot.as_ref().map(ViewSlot::view)
    }

    /// The day that is chosen, which is the first where it is a range. A tracked read.
    pub fn date(&self) -> Option<Date> {
        self.chosen().map(|(first, _)| first)
    }

    /// The days that are chosen, from the first to the last: just the one where it is not a range. A tracked read.
    pub fn days(&self) -> Option<RangeInclusive<Date>> {
        self.chosen().map(|(first, last)| first..=last)
    }

    /// The first and the last day that are chosen. A tracked read.
    pub(super) fn chosen(&self) -> Option<(Date, Date)> {
        self.settings().selection.days.read()
    }

    /// What is chosen as text, or the placeholder where there is nothing. A tracked read.
    pub fn text(&self) -> String {
        let settings = self.settings();

        match settings.selection.days.read() {
            Some((first, last)) => (settings.format)(first, last),
            None => {
                let environment = self.shared.environment.borrow().clone();

                settings.placeholder.get(&environment)
            }
        }
    }

    /// Chooses a day, or none, and closes the calendar if it is in a popover. A day that is not offered is left out, as is
    /// none where there has to be one. Where it is a range, the day is all of it.
    pub fn select(&self, date: Option<Date>) {
        self.choose(date.map(|date| (date, date)));
    }

    /// Chooses the days from the first to the last, as [`select`](Self::select) does one: `today.add_days(-6)..=today`.
    /// Where it is not a range, that is the first of them.
    pub fn select_days(&self, days: RangeInclusive<Date>) {
        let (first, last) = days.into_inner();

        if first <= last {
            let is_range = untrack(|| self.is_range());

            self.choose(Some((first, if is_range { last } else { first })));
        }
    }

    fn choose(&self, days: Option<(Date, Date)>) {
        let settings = untrack(|| self.settings());
        let is_offered = match days {
            Some((first, last)) => {
                untrack(|| settings.range.contains(first) && settings.range.contains(last))
            }
            None => settings.selection.is_optional,
        };

        if is_offered && untrack(|| self.is_enabled()) {
            settings.selection.days.write(days);
            self.open.set(false);
        }
    }

    /// Whether the day can be chosen. A tracked read.
    pub fn offers(&self, date: Date) -> bool {
        self.settings().range.contains(date)
    }

    /// Whether there can be nothing chosen, so that it can be cleared. A tracked read.
    pub fn is_optional(&self) -> bool {
        self.settings().selection.is_optional
    }

    /// Whether it is a range of days that is chosen, as in a [`DateRangePicker`]. A tracked read.
    pub fn is_range(&self) -> bool {
        self.settings().selection.is_range
    }

    /// The day that weeks begin on. A tracked read.
    pub fn first_weekday(&self) -> Weekday {
        self.settings().first_weekday
    }

    /// Whether the popover with the calendar is open. A tracked read.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Opens or closes the popover with the calendar. It does not open while the picker is disabled.
    pub fn set_open(&self, open: bool) {
        if !open || untrack(|| self.is_enabled()) {
            self.open.set(open);
        }
    }

    /// Whether it is open, for the popover of a style of your own.
    pub fn open_binding(&self) -> Binding<bool> {
        self.open.into()
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        self.shared.version.get();

        let environment = self.shared.environment.borrow().clone();

        !environment.get::<DisabledKey>()
    }

    /// The month with the day that is chosen, to choose one from. The arrow keys go from day to day, Page Up and Page Down
    /// from month to month, and with Shift from year to year.
    ///
    /// A range is chosen by its two ends, in either order, and Escape gives up one that has only the first.
    pub fn calendar(&self) -> View {
        View::new(CalendarNode {
            picker: self.clone(),
            takes_focus: false,
        })
    }
}

/// How a [`DatePicker`] and a [`DateRangePicker`] look.
pub trait DatePickerStyle: 'static {
    fn make_body(&self, picker: DatePickerConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyDatePickerStyle,
    key = DatePickerStyleKey,
    trait = DatePickerStyle,
    name = "elg.date_picker_style",
    default = DefaultDatePickerStyle,
    any_doc = "A style of date pickers as the environment holds it.",
    key_doc = "The style of the date pickers below, which is read when a date picker is made.",
}

/// Chooses a day: `DatePicker("Due", due)` for a `State<Date>`, or a `State<Option<Date>>`, which can be cleared.
pub struct DatePicker(DatePickerNode);

/// Chooses a range of days by its first and its last: `DateRangePicker("Stay", stay)` for a
/// `State<RangeInclusive<Date>>` or a `State<(Date, Date)>`, or for a state of an `Option` of them, which can be cleared.
///
/// It looks as the [`DatePickerStyle`] says, as a [`DatePicker`] does.
pub struct DateRangePicker(DatePickerNode);

#[crate::dot_helpers]
impl DatePicker {
    pub fn new(label: impl IntoLabel, selection: impl IntoDateBinding) -> Self {
        let mut picker = Self::unlabeled(selection);

        picker.0.label = Some(label.into_label());

        picker
    }

    pub fn unlabeled(selection: impl IntoDateBinding) -> Self {
        Self(DatePickerNode::new(DatePickerSettings::new(
            selection.into_date_binding().0,
            |date, _| short_text(date),
            "No date",
        )))
    }

    /// How the day is written on the button: `30 Dec 2026` unless set.
    pub fn format(mut self, format: impl Fn(Date) -> String + 'static) -> Self {
        self.0.settings.format = Rc::new(move |date, _| format(date));

        self
    }
}

#[crate::dot_helpers]
impl DateRangePicker {
    pub fn new(label: impl IntoLabel, selection: impl IntoDateRangeBinding) -> Self {
        let mut picker = Self::unlabeled(selection);

        picker.0.label = Some(label.into_label());

        picker
    }

    pub fn unlabeled(selection: impl IntoDateRangeBinding) -> Self {
        Self(DatePickerNode::new(DatePickerSettings::new(
            selection.into_date_range_binding().0,
            short_range,
            "No dates",
        )))
    }

    /// How the first and the last day are written on the button: `24 – 30 Dec 2026` unless set.
    pub fn format(mut self, format: impl Fn(Date, Date) -> String + 'static) -> Self {
        self.0.settings.format = Rc::new(format);

        self
    }
}

/// What the two pickers have in common.
macro_rules! date_picker_options {
    ($($picker:ident),*) => {$(
        #[crate::dot_helpers]
        impl $picker {
            /// The days that there are to choose from: a range such as `Date::today()..`, or a closure that returns one.
            /// All of them unless set.
            pub fn range(mut self, range: impl IntoDateBounds) -> Self {
                self.0.settings.range = range.into_date_bounds();

                self
            }

            /// The day that weeks begin on: Monday unless set.
            pub fn first_weekday(mut self, weekday: impl Into<Weekday>) -> Self {
                self.0.settings.first_weekday = weekday.into();

                self
            }

            /// What the button says where nothing is chosen.
            pub fn placeholder(mut self, placeholder: impl IntoProp<String>) -> Self {
                self.0.settings.placeholder = placeholder.into_prop();

                self
            }

            /// Overrides the style of this picker.
            pub fn style(mut self, style: impl DatePickerStyle) -> Self {
                self.0.style = Some(AnyDatePickerStyle::new(style));

                self
            }
        }

        impl IntoView for $picker {
            fn into_view(self) -> View {
                View::new(self.0)
            }
        }

        impl BasicView for $picker {}
    )*};
}

date_picker_options!(DatePicker, DateRangePicker);

struct DatePickerNode {
    label: Option<View>,
    settings: DatePickerSettings,
    style: Option<AnyDatePickerStyle>,
}

impl DatePickerNode {
    fn new(settings: DatePickerSettings) -> Self {
        Self {
            label: None,
            settings,
            style: None,
        }
    }
}

impl ViewNode for DatePickerNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| environment.get::<DatePickerStyleKey>()));
        let shared = Rc::new(DatePickerShared {
            settings: RefCell::new(self.settings.clone()),
            environment: RefCell::new(environment),
            version: State::new(0),
            label_slot: self.label.clone().map(ViewSlot::new),
        });
        let picker = DatePickerConfiguration {
            shared: shared.clone(),
            open: State::new(false),
        };

        // A date picker has no element of its own: its body is lowered in its place.
        let id = style.0.make_body(picker).lower(context);

        context.tree().keep_binding(id, "date_picker", shared);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<DatePickerNode>())
        else {
            return false;
        };

        let is_range = |node: &Self| node.settings.selection.is_range;

        if self.label.is_some() != old.label.is_some() || is_range(self) != is_range(old) {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "date_picker")
            .and_then(|entry| entry.downcast::<DatePickerShared>().ok())
        else {
            return false;
        };

        *shared.settings.borrow_mut() = self.settings.clone();
        *shared.environment.borrow_mut() = context.environment().clone();

        if let (Some(slot), Some(label)) = (&shared.label_slot, &self.label) {
            slot.update(label);
        }

        shared.version.set(shared.version.peek() + 1);

        true
    }
}

/// `30 Dec 2026`: with the month in letters, which reads the same everywhere.
fn short_text(date: Date) -> String {
    format!("{} {} {}", date.day(), &date.month_name()[..3], date.year())
}

/// `24 – 30 Dec 2026`: the month and the year once where both days have the same.
fn short_range(first: Date, last: Date) -> String {
    let month = |date: Date| (date.year(), date.month());
    let text = short_text(first);
    let begin = if first == last {
        return text;
    } else if month(first) == month(last) {
        first.day().to_string()
    } else if first.year() == last.year() {
        text.trim_end_matches(char::is_numeric)
            .trim_end()
            .to_owned()
    } else {
        text
    };

    format!("{begin} – {}", short_text(last))
}

/// `body` after the label of the picker, if it has one.
fn labeled(picker: &DatePickerConfiguration) -> Option<View> {
    let state = picker.clone();

    picker.label().map(|label| {
        label.foreground_style(enabled_foreground(Rc::new(move || state.is_enabled())))
    })
}

/// What is chosen on a bordered button that opens a calendar, with the label before it: the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultDatePickerStyle;

impl DatePickerStyle for DefaultDatePickerStyle {
    fn make_body(&self, picker: DatePickerConfiguration) -> View {
        let (text, open, cursor) = (picker.clone(), picker.clone(), picker.clone());
        let label = HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(6.0)
            .child(
                Image::system("phosphor.calendar-blank")
                    .into_view()
                    .font(Font::platform(14.0, Weight::Medium)),
            )
            .child(Text::new(Prop::from_fn(move || text.text())));
        let popover = picker.clone();
        let button = Button::new(label, move || open.set_open(!open.open.peek()))
            .style(BorderedButtonStyle)
            .pointer_style(enabled_cursor(Rc::new(move || cursor.is_enabled())))
            .popover_with(
                picker.open_binding(),
                move || calendar_panel(&popover),
                |options| {
                    options
                        .edge(FloatingEdge::Bottom)
                        .alignment(FloatingAlignment::Start)
                        .spacing(6.0)
                },
            );

        match labeled(&picker) {
            Some(label) => HStack::new()
                .alignment(VerticalAlignment::Center)
                .spacing(12.0)
                .child(label)
                .child(Spacer::new())
                .child(button)
                .into_view(),
            None => button,
        }
    }
}

/// The calendar in a popover, with today and no day within reach.
fn calendar_panel(picker: &DatePickerConfiguration) -> View {
    let today = Date::today();
    let action = |title: &str, date: Option<Date>, is_off: Rc<dyn Fn() -> bool>| {
        let (choose, enabled) = (picker.clone(), picker.clone());

        Button::new(title, move || choose.select(date))
            .style(PlainButtonStyle)
            .font(day_font(Weight::Medium))
            .foreground_style(Prop::from_environment(|environment: &EnvironmentValues| {
                environment.get::<TintKey>()
            }))
            .disabled(Prop::from_fn(move || !enabled.is_enabled() || is_off()))
    };
    let (offers, has) = (picker.clone(), picker.clone());
    let mut actions = HStack::new()
        .child(action(
            "Today",
            Some(today),
            Rc::new(move || !offers.offers(today)),
        ))
        .child(Spacer::new());

    if untrack(|| picker.is_optional()) {
        actions = actions.child(action("Clear", None, Rc::new(move || has.days().is_none())));
    }

    VStack::new()
        .spacing(10.0)
        .child(View::new(CalendarNode {
            picker: picker.clone(),
            takes_focus: true,
        }))
        .child(actions.into_view().padding_with(|o| o.horizontal(8.0)))
        .into_view()
        .frame_with(|o| o.width(calendar_width()).height(Length::Ideal))
}

/// The calendar in place, under the label.
#[derive(Debug, Clone, Copy, Default)]
pub struct CalendarDatePickerStyle;

impl DatePickerStyle for CalendarDatePickerStyle {
    fn make_body(&self, picker: DatePickerConfiguration) -> View {
        match labeled(&picker) {
            Some(label) => VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(8.0)
                .child(label)
                .child(picker.calendar())
                .into_view(),
            None => picker.calendar(),
        }
    }
}

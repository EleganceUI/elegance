//! Shared range math, pointer drag/touch-deferral state machine, track geometry, and classic knob
//! visuals for [`Slider`](crate::Slider) and [`RangeSlider`](crate::RangeSlider).

use crate::controls::control::{length_here, shadow_here};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::gestures::{AxisDragTracker, AxisDragUpdate, DragAxis};
use crate::events::{EventResult, PointerEvent, PointerKind, contains};
use crate::ext::{LayoutExt, StyleExt};
use crate::graphics::shapes::Shape;
use crate::stacks::ZStack;
use crate::styles::theme::{ThemeColor, TintKey};
use crate::view::{IntoView, View};
use elg_geometry::{Axis, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton, PointerSource};
use std::rc::Rc;

/// Validated slider range: a finite minimum, a finite maximum strictly above it, and a non-negative
/// step (`0.0` for continuous).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SliderRange {
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
}

impl SliderRange {
    /// Normalizes app-provided `(min, max, step)`. Non-finite minimums become `0.0`; non-finite or
    /// non-increasing maximums become `min + 1.0` (or the next representable float above `min`);
    /// non-positive or non-finite steps become `0.0`.
    pub(crate) fn new(min: f64, max: f64, step: f64) -> Self {
        // Far enough in from the ends of what a float holds that the length of the range is finite.
        let limit = f64::MAX / 4.0;
        let min = if min.is_finite() {
            min.clamp(-limit, limit)
        } else {
            0.0
        };
        let max = if max.is_finite() && max > min {
            max.min(limit)
        } else {
            min + 1.0
        };

        // Where adding 1 changes nothing, the next representable float is the end.
        let max = if max > min { max } else { next_above(min) };
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            0.0
        };

        Self { min, max, step }
    }

    /// [`new`](Self::new) for a number that may be a whole one, which goes in steps of whole numbers.
    pub(crate) fn of(is_whole: bool, min: f64, max: f64, step: f64) -> Self {
        let range = Self::new(min, max, step);

        Self {
            step: if is_whole {
                range.step.round().max(1.0)
            } else {
                range.step
            },
            ..range
        }
    }

    /// Position of `value` within `[min, max]`, clamped to `0.0..=1.0`.
    pub(crate) fn fraction(self, value: f64) -> f32 {
        let fraction = ((value - self.min) / (self.max - self.min)) as f32;

        if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        }
    }

    /// Value corresponding to a `0.0..=1.0` fraction along the range.
    pub(crate) fn value_at(self, fraction: f32) -> f64 {
        self.min + f64::from(fraction) * (self.max - self.min)
    }

    /// Snaps `value` to the nearest step from `min` (when `step > 0`) and clamps inside `[min, max]`.
    pub(crate) fn settle(self, value: f64) -> f64 {
        if value.is_nan() {
            return self.min;
        }

        let value = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };

        value.clamp(self.min, self.max)
    }

    /// Arrow-key step: `step`, or one twentieth of the range.
    pub(crate) fn increment(self) -> f64 {
        if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) / 20.0
        }
    }

    /// Page Up / Page Down step: one tenth of the range, at least one increment.
    pub(crate) fn page(self) -> f64 {
        self.increment().max((self.max - self.min) / 10.0)
    }

    /// Target value for a slider navigation key from `current`, or `None` for other keys.
    pub(crate) fn key_target(self, current: f64, key: Key) -> Option<f64> {
        let current = if current.is_nan() { self.min } else { current };

        let target = match key {
            Key::Left | Key::Down => current - self.increment(),
            Key::Right | Key::Up => current + self.increment(),
            Key::PageDown => current - self.page(),
            Key::PageUp => current + self.page(),
            Key::Home => self.min,
            Key::End => self.max,
            _ => return None,
        };

        Some(target)
    }
}

/// The smallest finite float strictly above `value`.
fn next_above(value: f64) -> f64 {
    let bits = value.to_bits();

    f64::from_bits(if value >= 0.0 { bits + 1 } else { bits - 1 })
}

/// Where the values of a slider are in its frame: from left to right, or from the bottom to the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rail {
    pub(crate) axis: Axis,
    /// The frame of the slider.
    pub(crate) frame: Rect,
    /// The length of the thumb along the axis. Its middle goes no further than half of that to the ends.
    pub(crate) thumb: f32,
}

impl Rail {
    /// How far the middle of the thumb goes.
    pub(crate) fn length(self) -> f32 {
        (along(self.axis, self.frame.size()) - self.thumb).max(1.0)
    }

    /// What a part gets that is `length` long and, if it is said, `across` wide.
    pub(crate) fn offer(self, length: f32, across: Option<f32>) -> ProposedSize {
        offer(self.axis, Some(length), across)
    }

    /// The fraction, from 0 to 1, that `point` is at.
    pub(crate) fn fraction_at(self, point: Point) -> f32 {
        let from_start = match self.axis {
            Axis::Horizontal => point.x - self.frame.x,
            Axis::Vertical => self.frame.max_y() - point.y,
        };
        let fraction = ((from_start - self.thumb * 0.5) / self.length()).clamp(0.0, 1.0);

        if fraction.is_nan() { 0.0 } else { fraction }
    }

    /// The corner of a part of `size` with its middle at `fraction`, in the middle across.
    pub(crate) fn place(self, size: Size, fraction: f32) -> Point {
        let at = self.thumb * 0.5 + fraction * self.length();

        match self.axis {
            Axis::Horizontal => Point::new(
                self.frame.x + at - size.width * 0.5,
                self.frame.y + (self.frame.height - size.height) * 0.5,
            ),
            Axis::Vertical => Point::new(
                self.frame.x + (self.frame.width - size.width) * 0.5,
                self.frame.max_y() - at - size.height * 0.5,
            ),
        }
    }

    /// The corner of a part of `size` that begins at `fraction`.
    pub(crate) fn place_from(self, size: Size, fraction: f32) -> Point {
        let middle = self.place(size, fraction);

        match self.axis {
            Axis::Horizontal => Point::new(middle.x + size.width * 0.5, middle.y),
            Axis::Vertical => Point::new(middle.x, middle.y - size.height * 0.5),
        }
    }

    /// The bar that stands for the slider while its content is redacted, and the radius of its corners.
    pub(crate) fn placeholder(self) -> (Rect, f32) {
        let across = across(self.axis, self.frame.size());
        let bar = (across * 0.45).clamp(6.0_f32.min(across), across);
        let size = sized(self.axis, along(self.axis, self.frame.size()), bar);
        let at = Point::new(
            self.frame.x + (self.frame.width - size.width) * 0.5,
            self.frame.y + (self.frame.height - size.height) * 0.5,
        );

        (Rect::new(at.x, at.y, size.width, size.height), bar * 0.5)
    }
}

/// The length of `size` along `axis`.
pub(crate) fn along(axis: Axis, size: Size) -> f32 {
    match axis {
        Axis::Horizontal => size.width,
        Axis::Vertical => size.height,
    }
}

/// The length of `size` across `axis`.
pub(crate) fn across(axis: Axis, size: Size) -> f32 {
    match axis {
        Axis::Horizontal => size.height,
        Axis::Vertical => size.width,
    }
}

/// A size of `along` along `axis` and `across` across it.
pub(crate) fn sized(axis: Axis, along: f32, across: f32) -> Size {
    match axis {
        Axis::Horizontal => Size::new(along, across),
        Axis::Vertical => Size::new(across, along),
    }
}

pub(crate) fn offer(axis: Axis, along: Option<f32>, across: Option<f32>) -> ProposedSize {
    match axis {
        Axis::Horizontal => ProposedSize {
            width: along,
            height: across,
        },
        Axis::Vertical => ProposedSize {
            width: across,
            height: along,
        },
    }
}

/// The length a slider takes of what it is offered, and `default` where that is open.
pub(crate) fn length_for(axis: Axis, proposal: ProposedSize, default: f32) -> f32 {
    match axis {
        Axis::Horizontal => proposal.width,
        Axis::Vertical => proposal.height,
    }
    .filter(|length| length.is_finite())
    .unwrap_or(default)
}

/// Callbacks supplied by a concrete slider handler to [`SliderDrag::handle_pointer`].
pub(crate) trait SliderDragHooks<T: Copy> {
    fn enabled(&self) -> bool;
    /// The direction that the thumb goes in.
    fn axis(&self) -> Axis;
    fn pick_target(&self, at: Point, frame: Rect) -> T;
    fn on_activate(&self, target: T);
    fn on_pressed(&self, target: Option<T>);
    fn on_editing(&self, editing: bool);
    fn write_at(&self, target: T, at: Point, frame: Rect);
}

/// Shared pointer-drag and touch-scroll-deferral state machine for single- and dual-thumb sliders.
pub(crate) struct SliderDrag<T: Copy> {
    dragging: Option<T>,
    touch: AxisDragTracker<T>,
}

impl<T: Copy> Default for SliderDrag<T> {
    fn default() -> Self {
        Self {
            dragging: None,
            touch: AxisDragTracker::default(),
        }
    }
}

impl<T: Copy> SliderDrag<T> {
    fn end_drag(&mut self, hooks: &impl SliderDragHooks<T>) -> bool {
        hooks.on_pressed(None);

        if self.dragging.take().is_some() {
            hooks.on_editing(false);

            return true;
        }

        false
    }

    pub(crate) fn handle_pointer(
        &mut self,
        event: &PointerEvent,
        frame: Rect,
        hooks: &impl SliderDragHooks<T>,
    ) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.touch.cancel();
            self.end_drag(hooks);

            return EventResult::consumed();
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                if !hooks.enabled() {
                    return EventResult {
                        consumed: true,
                        cancellable: true,
                        ..EventResult::NONE
                    };
                }

                let target = hooks.pick_target(event.location, frame);

                // On touch, defer mutation until a drag along the slider locks or release (tap), so a
                // touch scroll across it that starts over the slider does not jump its value.
                if event.source == PointerSource::Touch {
                    self.touch.begin(event.window_location, target);

                    return EventResult {
                        consumed: true,
                        redraw: false,
                        cancellable: true,
                    };
                }

                // A press while one is already down (e.g. lost release) continues the same drag.
                if self.dragging.replace(target).is_none() {
                    hooks.on_editing(true);
                }

                hooks.on_activate(target);
                hooks.on_pressed(Some(target));
                hooks.write_at(target, event.location, frame);

                // Follow the pointer directly so outer gestures cannot steal the drag.
                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Move => {
                match self
                    .touch
                    .check_move(event.window_location, DragAxis::from(hooks.axis()))
                {
                    AxisDragUpdate::Pending => {
                        if !hooks.enabled() {
                            self.touch.cancel();

                            return EventResult::consumed();
                        }

                        return EventResult {
                            consumed: true,
                            redraw: false,
                            cancellable: true,
                        };
                    }
                    AxisDragUpdate::Locked(_, target) => {
                        if !hooks.enabled() {
                            return EventResult::consumed();
                        }

                        self.dragging = Some(target);
                        hooks.on_editing(true);
                        hooks.on_activate(target);
                        hooks.on_pressed(Some(target));
                        hooks.write_at(target, event.location, frame);

                        return EventResult {
                            consumed: true,
                            redraw: true,
                            cancellable: false,
                        };
                    }
                    AxisDragUpdate::Idle => {}
                }

                let Some(target) = self.dragging else {
                    return EventResult::NONE;
                };

                if !hooks.enabled() {
                    return EventResult::consumed();
                }

                hooks.write_at(target, event.location, frame);

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Up => {
                if let Some((_, target)) = self.touch.take_pending() {
                    if hooks.enabled() && contains(frame, event.location) {
                        hooks.on_activate(target);
                        hooks.on_editing(true);
                        hooks.write_at(target, event.location, frame);
                        hooks.on_editing(false);
                    }

                    return EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    };
                }

                self.end_drag(hooks);

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            _ => EventResult::NONE,
        }
    }
}

/// Classic capsule track view shared by [`KnobSliderStyle`](crate::KnobSliderStyle) and
/// [`KnobRangeSliderStyle`](crate::KnobRangeSliderStyle).
pub(crate) fn knob_track(track_color: Option<Prop<Color>>, thickness: f32, axis: Axis) -> View {
    let color = track_color.unwrap_or_else(|| ThemeColor::Outline.into_prop());

    Shape::capsule()
        .fill(Prop::from_environment(
            move |environment: &EnvironmentValues| ShapeStyle::Color(color.get(environment)),
        ))
        .into_view()
        .frame_with(move |o| match axis {
            Axis::Horizontal => o.height(thickness),
            Axis::Vertical => o.width(thickness),
        })
}

/// Classic tinted capsule fill view shared by both knob slider styles.
pub(crate) fn knob_fill(
    fill_color: Option<Prop<Color>>,
    thickness: f32,
    axis: Axis,
    is_enabled: Rc<dyn Fn() -> bool>,
) -> View {
    Shape::capsule()
        .fill(Prop::from_environment(
            move |environment: &EnvironmentValues| {
                let base = match &fill_color {
                    Some(color) => color.get(environment),
                    None => environment.get::<TintKey>(),
                };

                ShapeStyle::Color(if is_enabled() {
                    base
                } else {
                    base.with_opacity(
                        environment.token_opacity("classic.opacity.disabled.slider.fill"),
                    )
                })
            },
        ))
        .into_view()
        .frame_with(move |o| match axis {
            Axis::Horizontal => o.height(thickness),
            Axis::Vertical => o.width(thickness),
        })
}

/// Classic round slider knob layered with a shadow when enabled and without one when disabled.
pub(crate) fn knob_thumb(
    size: f32,
    is_enabled: Rc<dyn Fn() -> bool>,
    is_pressed: Rc<dyn Fn() -> bool>,
    is_hovered: Rc<dyn Fn() -> bool>,
) -> View {
    let make = |shadow: bool| {
        let (enabled, pressed, hovered) =
            (is_enabled.clone(), is_pressed.clone(), is_hovered.clone());
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = environment.token_colour("classic.color.slider.knob");

            ShapeStyle::Color(if !enabled() {
                environment.color(ThemeColor::SurfaceRaised)
            } else if pressed() {
                base.mix(
                    Color::BLACK,
                    environment.token_opacity("classic.opacity.pressed.slider.knob"),
                )
            } else if hovered() {
                base.mix(
                    environment.get::<TintKey>(),
                    environment.token_opacity("classic.opacity.hover.slider.knob"),
                )
            } else {
                base
            })
        });
        let outline = Prop::from_environment(|environment: &EnvironmentValues| {
            environment
                .color(ThemeColor::Outline)
                .with_opacity(environment.token_opacity("classic.opacity.border.slider_knob"))
        });
        let knob = Shape::circle()
            .fill(fill)
            .into_view()
            .overlay(
                Shape::circle().stroke_border(outline, length_here("classic.border.slider.knob")),
            )
            .frame(size, size);

        if shadow {
            knob.shadow(shadow_here("classic.shadow.slider.knob"))
        } else {
            knob
        }
    };

    let (enabled_a, enabled_b) = (is_enabled.clone(), is_enabled.clone());

    ZStack::new()
        .child(make(true).opacity(Prop::from_fn(move || if enabled_a() { 1.0 } else { 0.0 })))
        .child(make(false).opacity(Prop::from_fn(move || if enabled_b() { 0.0 } else { 1.0 })))
        .into_view()
}

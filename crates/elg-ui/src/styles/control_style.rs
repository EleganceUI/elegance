//! Subtree-wide styling for controls and floating surfaces.

use crate::controls::button::{
    AnyButtonStyle, BorderedButtonStyle, PlainButtonStyle, ProminentButtonStyle,
};
use crate::controls::checkbox::{AnyCheckboxStyle, BoxCheckboxStyle};
use crate::controls::color_picker::{AnyColorPickerStyle, DefaultColorPickerStyle};
use crate::controls::combo_box::{AnyComboBoxStyle, DefaultComboBoxStyle};
use crate::controls::disclosure::{AnyDisclosureGroupStyle, DefaultDisclosureGroupStyle};
use crate::controls::link::{AnyLinkStyle, DefaultLinkStyle, PlainLinkStyle};
use crate::controls::number_input::{
    AnyNumberInputStyle, BoxNumberInputStyle, PlainNumberInputStyle,
};
use crate::controls::picker::{AnyPickerStyle, RadioPickerStyle, SegmentedPickerStyle};
use crate::controls::progress::{
    AnyProgressStyle, CircularProgressStyle, DefaultProgressStyle, LinearProgressStyle,
};
use crate::controls::range_slider::{AnyRangeSliderStyle, KnobRangeSliderStyle};
use crate::controls::row_selection::{AnyRowStyle, HighlightRowStyle, PlainRowStyle};
use crate::controls::slider::{AnySliderStyle, KnobSliderStyle};
use crate::controls::stepper::{AnyStepperStyle, DefaultStepperStyle};
use crate::controls::table::{AnyTableStyle, DefaultTableStyle};
use crate::controls::tabs::{AnyTabStyle, CardTabStyle, PillTabStyle, UnderlineTabStyle};
use crate::controls::toggle::{AnyToggleStyle, SwitchToggleStyle};
use crate::floating::alert::{AnyAlertStyle, DefaultAlertStyle};
use crate::floating::popover::{AnyPopoverStyle, DefaultPopoverStyle, PlainPopoverStyle};
use crate::floating::sheet::{AnySheetStyle, DefaultSheetStyle, PlainSheetStyle};
use crate::floating::tooltip::{AnyTooltipStyle, DefaultTooltipStyle, PlainTooltipStyle};
use crate::menus::menu::{AnyMenuStyle, DefaultMenuStyle, PlainMenuStyle};
use crate::menus::menu_picker::MenuPickerStyle;
use crate::navigation::navigation_style::{
    AnyNavigationStackStyle, BarNavigationStackStyle, PlainNavigationStackStyle,
};
use crate::text::text_field::{
    AnyTextFieldStyle, PlainTextFieldStyle, RoundedBorderTextFieldStyle,
};
use crate::view::View;

/// A control or surface style that can be applied to every matching view in a subtree via
/// [`EnvironmentExt::control_style`](crate::EnvironmentExt::control_style).
///
/// Every built-in style struct (such as [`BorderedButtonStyle`] or [`PlainRowStyle`]) and every
/// type-erased `Any*Style` wrapper (such as [`AnyButtonStyle::new`]) implements this trait.
/// Custom styles can either be wrapped with `Any*Style::new(style)` or implement `ControlStyle`
/// directly.
pub trait ControlStyle: 'static {
    /// Wraps `view` so descendants inherit this style from the environment.
    fn apply(self, view: View) -> View;
}

macro_rules! impl_control_style {
    ($($any:ident: [$($style:ty),+ $(,)?]),+ $(,)?) => {
        $(
            $(
                impl ControlStyle for $style {
                    fn apply(self, view: View) -> View {
                        $any::new(self).apply(view)
                    }
                }
            )+
        )+
    };
}

impl_control_style! {
    AnyButtonStyle: [ProminentButtonStyle, BorderedButtonStyle, PlainButtonStyle],
    AnyCheckboxStyle: [BoxCheckboxStyle],
    AnyColorPickerStyle: [DefaultColorPickerStyle],
    AnyComboBoxStyle: [DefaultComboBoxStyle],
    AnyDisclosureGroupStyle: [DefaultDisclosureGroupStyle],
    AnyLinkStyle: [DefaultLinkStyle, PlainLinkStyle],
    AnyNumberInputStyle: [BoxNumberInputStyle, PlainNumberInputStyle],
    AnyPickerStyle: [SegmentedPickerStyle, RadioPickerStyle, MenuPickerStyle],
    AnyProgressStyle: [LinearProgressStyle, CircularProgressStyle, DefaultProgressStyle],
    AnyRangeSliderStyle: [KnobRangeSliderStyle],
    AnyRowStyle: [PlainRowStyle, HighlightRowStyle],
    AnySliderStyle: [KnobSliderStyle],
    AnyStepperStyle: [DefaultStepperStyle],
    AnyTableStyle: [DefaultTableStyle],
    AnyTabStyle: [UnderlineTabStyle, PillTabStyle, CardTabStyle],
    AnyToggleStyle: [SwitchToggleStyle],
    AnyTextFieldStyle: [RoundedBorderTextFieldStyle, PlainTextFieldStyle],
    AnyNavigationStackStyle: [PlainNavigationStackStyle, BarNavigationStackStyle],
    AnyAlertStyle: [DefaultAlertStyle],
    AnyPopoverStyle: [DefaultPopoverStyle, PlainPopoverStyle],
    AnySheetStyle: [DefaultSheetStyle, PlainSheetStyle],
    AnyTooltipStyle: [DefaultTooltipStyle, PlainTooltipStyle],
    AnyMenuStyle: [DefaultMenuStyle, PlainMenuStyle],
}

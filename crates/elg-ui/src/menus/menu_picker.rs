//! A picker as a button that opens a menu of its options.

use crate::controls::button::{BorderedButtonStyle, ButtonExt};
use crate::controls::picker::{PickerConfiguration, PickerStyle};
use crate::environment::prop::Prop;
use crate::menus::menu::{Menu, MenuButton, MenuItem};
use crate::text::Text;
use crate::view::{IntoView, View};

/// The chosen option on a bordered button that opens a menu of the options, the chosen one with a
/// check mark.
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuPickerStyle;

impl PickerStyle for MenuPickerStyle {
    fn make_body(&self, picker: PickerConfiguration) -> View {
        let shown = picker.clone();
        let title = Prop::from_fn(move || {
            shown
                .selected()
                .and_then(|index| shown.labels().get(index).cloned())
                .unwrap_or_default()
        });

        MenuButton::new(Text::new(title), move || {
            let items = picker.labels().iter().enumerate().map(|(index, label)| {
                let (chosen, choose) = (picker.clone(), picker.clone());

                MenuItem::new(label.clone(), move || choose.select(index))
                    .checked(Prop::from_fn(move || chosen.selected() == Some(index)))
            });

            Menu::new().children(items).into_view()
        })
        .into_view()
        .button_style(BorderedButtonStyle)
    }
}

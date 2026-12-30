//! A picker as a button that opens a menu of its options.

use crate::controls::button::{BorderedButtonStyle, Button};
use crate::controls::picker::{PickerConfiguration, PickerStyle};
use crate::environment::prop::Prop;
use crate::ext::{OverlayExt, Placement};
use crate::graphics::icon::{Icon, icon};
use crate::menus::menu::{Menu, MenuItem};
use crate::stacks::HStack;
use crate::text::font::Weight;
use crate::view::View;
use crate::view::foreach::ForEach;
use elg_animation::Transition;
use elg_reactive::State;

/// The chosen option on a bordered button that opens a menu of the options, the chosen one with a
/// check mark.
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuPickerStyle;

impl PickerStyle for MenuPickerStyle {
    fn make_body(&self, picker: PickerConfiguration) -> View {
        let (chosen, labels) = (picker.clone(), picker.clone());
        let title = ForEach::new(
            Prop::from_fn(move || Vec::from_iter(chosen.selected())),
            |index| *index,
            move |index| {
                labels
                    .labels()
                    .get(*index)
                    .cloned()
                    .unwrap_or_default()
                    .transition(Transition::identity())
            },
        )
        .of_a_choice();

        let label = HStack::new().spacing(6.0).child(title).child(icon(
            Icon::ChevronDown,
            12.0,
            Weight::Bold,
        ));
        let open = State::new(false);
        let button = Button::new(label, move || open.set(true)).style(BorderedButtonStyle);

        button.menu(open, move || {
            let items = picker.labels().iter().enumerate().map(|(index, label)| {
                let (chosen, choose) = (picker.clone(), picker.clone());

                MenuItem::new(label.clone(), move || choose.select(index))
                    .checked(Prop::from_fn(move || chosen.selected() == Some(index)))
            });

            Menu::new().children(items)
        })
    }
}

//! Modifiers with named arguments: each form that the DSL has compiles, which is what makes a
//! missing `_with` method or a setter of an option fail here and not in an app.

use elegance::prelude::*;

#[test]
fn modifiers_take_their_options_by_name() {
    let view = elg! {
        Rectangle()
            .fill(.accent)
            .frame(width: 50, height: 20, alignment: .leading)
            .on_click(move |_| {}, count: 2)
    };

    let _ = view.into_view();
}

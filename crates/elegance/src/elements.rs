//! The views as elements of `elg!`: how each is made from the positional arguments of the DSL, and
//! what its trailing block is.

use crate::dsl::{ElgChildren, ElgNew};
use elg_ui::{
    Button, HStack, IntoLabel, IntoProp, IntoView, Rectangle, Spacer, Text, VStack, View, ZStack,
};

impl<S: IntoProp<String>> ElgNew<(S,)> for Text {
    type Out = Text;

    fn elg_new((content,): (S,)) -> Text {
        Text::new(content)
    }
}

impl<L: IntoLabel, F: Fn() + 'static> ElgNew<(L, F)> for Button {
    type Out = Button;

    fn elg_new((label, action): (L, F)) -> Button {
        Button::new(label, action)
    }
}

impl ElgNew<()> for Spacer {
    type Out = Spacer;

    fn elg_new((): ()) -> Spacer {
        Spacer::new()
    }
}

impl ElgNew<()> for Rectangle {
    type Out = Rectangle;

    fn elg_new((): ()) -> Rectangle {
        Rectangle
    }
}

macro_rules! stacks {
    ($($stack:ident),*) => {$(
        impl ElgNew<()> for $stack {
            type Out = $stack;

            fn elg_new((): ()) -> $stack {
                $stack::new()
            }
        }

        impl ElgChildren for $stack {
            type Out = $stack;

            fn elg_children(self, children: Vec<View>) -> $stack {
                self.children(children)
            }
        }
    )*};
}

stacks!(VStack, HStack, ZStack);

/// Makes a view of the children of a block that takes exactly one.
#[allow(dead_code)]
fn only(children: Vec<View>) -> View {
    crate::dsl::single(children).into_view()
}

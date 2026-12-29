//! Icons: the names of the sets, how a set is registered, and the label that has one.

mod common;

use common::Window;
use elg_core::{Error, ErrorKind};
use elg_geometry::{ProposedSize, Rect, Size};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    Font, IconFont, IconNames, IconSetOptions, IconVariant, Image, IntoView, Label, Layout,
    LayoutChild, LayoutExt, LayoutModifier, ModifierExt, StyleExt, TextExt, register_icon_set,
};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

/// What `f` panics with, which is an error.
fn error_of(f: impl FnOnce()) -> Error {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("it panics");

    payload
        .downcast_ref::<Error>()
        .cloned()
        .expect("with an error")
}

/// A font that is not one: registering only records it.
fn fake() -> IconFont {
    IconFont::Data(std::sync::Arc::from(&[0u8, 1, 0, 0][..]))
}

fn options(names: &str) -> IconSetOptions {
    IconSetOptions {
        font: Some(fake()),
        names: IconNames::Text(names.to_owned()),
        ..IconSetOptions::default()
    }
}

#[test]
fn the_built_in_set_has_icons_by_name_with_the_set_and_a_variant_optional() {
    for name in [
        "phosphor.heart",
        "phosphor.heart.fill",
        "heart",
        "heart.fill",
        "magnifying-glass",
    ] {
        let _ = Image::system(name).into_view();
    }

    let _ = Label::new("Search", Image::system("magnifying-glass")).into_view();
}

#[test]
fn an_unknown_icon_is_a_usage_error_that_names_the_nearest() {
    let error = error_of(|| {
        Image::system("phosphor.hart");
    });

    assert_eq!(error.kind(), ErrorKind::Usage);

    let message = error.to_string();

    assert!(message.contains("no icon \"hart\""), "{message}");
    assert!(message.contains("\"phosphor.heart\""), "{message}");

    let error = error_of(|| {
        Image::system("nowhere.heart.fill");
    });

    assert!(error.to_string().contains("nowhere"), "{error}");
}

#[test]
fn sets_are_registered_from_css_json_and_lines_of_codepoints() {
    register_icon_set(
        "test-css",
        options(
            ".ti.ti-star:before { content: \"\\e900\"; }\n.ti.ti-moon:before { content: \"\\e901\"; }\n",
        ),
    )
    .expect("css");
    register_icon_set(
        "test-json",
        options("{\"bolt\": \"e902\", \"cloud\": 59651}"),
    )
    .expect("json");
    register_icon_set("test-points", options("home e88a\nsearch e8b6\n")).expect("points");

    for name in [
        "test-css.star",
        "test-css.moon",
        "test-json.bolt",
        "test-json.cloud",
        "test-points.home",
        "test-points.search",
    ] {
        let _ = Image::system(name);
    }

    // The prefix that the names of the css have in common is not part of them.
    let error = error_of(|| {
        Image::system("test-css.ti-star");
    });

    assert_eq!(error.kind(), ErrorKind::Usage);
}

#[test]
fn a_set_that_cannot_be_registered_leaves_nothing_behind_and_says_why() {
    register_icon_set("test-once", options("a e900\n")).expect("the first time");

    let again = register_icon_set("test-once", options("a e900\n")).unwrap_err();

    assert!(again.to_string().contains("already registered"), "{again}");
    assert!(
        register_icon_set(
            "test-once",
            IconSetOptions {
                replace: true,
                ..options("a e900\n")
            }
        )
        .is_ok()
    );

    for (name, set) in [
        ("has.dot", options("a e900\n")),
        (
            "test-no-font",
            IconSetOptions {
                font: None,
                ..options("a e900\n")
            },
        ),
        (
            "test-no-names",
            IconSetOptions {
                names: IconNames::None,
                ..options("a e900\n")
            },
        ),
        (
            "test-bad-variant",
            IconSetOptions {
                variants: vec![IconVariant {
                    name: String::new(),
                    font: fake(),
                    names: IconNames::None,
                }],
                ..options("a e900\n")
            },
        ),
    ] {
        let error = register_icon_set(name, set).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Usage, "{name}");
    }

    let missing = register_icon_set(
        "test-missing-names",
        IconSetOptions {
            names: IconNames::File("missing-names.css".into()),
            ..options("a e900\n")
        },
    )
    .unwrap_err();

    assert_eq!(missing.kind(), ErrorKind::Resource);

    for name in [
        "test-bad-variant.a",
        "test-no-font.a",
        "test-missing-names.a",
    ] {
        let error = error_of(|| {
            Image::system(name);
        });

        assert_eq!(error.kind(), ErrorKind::Usage, "{name}");
    }

    // The built-in set cannot be taken over by accident.
    let phosphor = register_icon_set("phosphor", options("a e900\n")).unwrap_err();

    assert!(
        phosphor.to_string().contains("already registered"),
        "{phosphor}"
    );
    let _ = Image::system("phosphor.heart");
}

#[test]
fn a_variant_has_a_font_of_its_own_and_may_have_names_of_its_own() {
    register_icon_set(
        "test-variants",
        IconSetOptions {
            variants: vec![IconVariant {
                name: "duo".to_owned(),
                font: fake(),
                names: IconNames::Text(
                    ".d.d-a:before { content: \"\\e910\"; }\n.d.d-a:after { content: \"\\e911\"; opacity: 0.2; }\n.d.d-b:before { content: \"\\e912\"; }\n"
                        .to_owned(),
                ),
            }],
            ..options("a e900\nb e901\n")
        },
    )
    .expect("a set with a variant");

    let _ = Image::system("test-variants.a");
    let _ = Image::system("test-variants.a.duo");

    // The names of the variant are its own: "c" is not one of them.
    let error = error_of(|| {
        Image::system("test-variants.c.duo");
    });

    assert_eq!(error.kind(), ErrorKind::Usage);
}

#[test]
fn registering_from_several_threads_at_once_works() {
    let threads: Vec<_> = (0..8)
        .map(|i| {
            std::thread::spawn(move || {
                register_icon_set(
                    &format!("test-thread-{i}"),
                    IconSetOptions {
                        replace: true,
                        ..options("a e900\n")
                    },
                )
                .expect("registered")
            })
        })
        .collect();

    for thread in threads {
        thread.join().expect("a thread");
    }

    for i in 0..8 {
        let _ = Image::system(format!("test-thread-{i}.a"));
    }
}

#[test]
fn an_icon_is_a_glyph_that_takes_the_size_of_the_font_and_a_label_has_a_gap_and_a_title() {
    let size = |font: Font| {
        let window = Window::fill(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(Image::system("heart"))
                .into_view()
                .font(font),
        );

        window.tree.frame(window.root).expect("placed").size()
    };
    let small = size(Font::platform(15.0, 400u16));
    let large = size(Font::platform(30.0, 400u16));

    assert!(small.width > 5.0 && small.height > 10.0, "{small:?}");
    assert!(
        (large.width - 2.0 * small.width).abs() < 0.1,
        "{small:?} {large:?}"
    );

    // The title follows the icon at a distance of 6.
    let window = Window::fill(Label::new("Search", Image::system("magnifying-glass")));
    let text = window.tree.frame(window.root).expect("placed");
    let icon = Image::system("magnifying-glass");
    let alone = Window::fill(icon.into_view());
    let width = alone.tree.frame(alone.root).expect("placed").width;

    assert!(text.width > width + 6.0, "{text:?} {width}");
}

/// The glyphs that a window draws.
fn glyphs(window: &Window) -> Vec<u32> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run.glyphs.iter().map(|glyph| glyph.glyph)),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn the_name_of_an_icon_follows_state() {
    let open = State::new(false);
    let name = move || {
        if open.get() {
            "caret-down"
        } else {
            "caret-right"
        }
    };
    let mut window = Window::fill(Image::system(name));
    let mut shows = |icon: &str| {
        window.frame();
        window.relayout();

        glyphs(&window) == glyphs(&Window::fill(Image::system(icon)))
    };

    assert!(shows("caret-right") && !shows("caret-down"));

    open.set(true);

    assert!(shows("caret-down") && !shows("caret-right"));
}

/// Notes the first and the last baseline of its content.
struct Baselines(Rc<Cell<[Option<f32>; 2]>>);

impl LayoutModifier for Baselines {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        self.0
            .set([false, true].map(|last| content.text_baseline(layout, proposal, last)));

        content.size_that_fits(layout, proposal)
    }

    fn place(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: LayoutChild) {}
}

#[test]
fn an_icon_that_changes_has_the_baseline_of_one_that_does_not_also_with_modifiers() {
    let name = State::new("heart");
    let baseline = |icon: Image| {
        let found = Rc::new(Cell::new([None; 2]));
        let icon = icon.into_view().opacity(0.5).padding(3.0);

        Window::fill(icon.layout_modifier(Baselines(found.clone())));

        found.get()
    };
    let still = baseline(Image::system("heart"));

    assert!(still[0].is_some_and(|baseline| baseline > 3.0), "{still:?}");
    assert_eq!(baseline(Image::system(move || name.get())), still);
}

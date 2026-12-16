//! Gradients, shadows, blur, a path and a rotation, for the browser: `cargo xtask web effects_web
//! --serve`. It is what the renderer has beyond rectangles and text, to be compared between WebGPU
//! and WebGL. On other targets this file is empty.
#![cfg(target_arch = "wasm32")]

use elegance::prelude::*;
use elg_geometry::{FillRule, Path, Point};
use elg_paint::{Color, GradientStop, LinearGradient, RadialGradient, Shadow, ShapeStyle, Stops};
use elg_text::{FontDescription, FontLibrary, Weight};
use wasm_bindgen::prelude::*;

const REGULAR: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Regular-golden.ttf");
const BOLD: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Bold-golden.ttf");

fn color(r: f32, g: f32, b: f32) -> Color {
    Color::new(r, g, b, 1.0)
}

fn stops(from: Color, to: Color) -> Stops {
    Stops(vec![
        GradientStop::new(from, 0.0),
        GradientStop::new(to, 1.0),
    ])
}

fn linear() -> View {
    let gradient = LinearGradient {
        stops: stops(color(1.0, 0.2, 0.2), color(0.2, 0.2, 1.0)),
        start: UnitPoint::LEADING,
        end: UnitPoint::TRAILING,
    };

    Rectangle
        .fill(ShapeStyle::Linear(gradient))
        .frame(80.0, 50.0)
}

fn radial() -> View {
    let gradient = RadialGradient {
        stops: stops(color(1.0, 0.9, 0.2), color(0.1, 0.4, 0.2)),
        center: UnitPoint::CENTER,
        start_radius: 0.0,
        end_radius: 40.0,
    };

    Rectangle
        .fill(ShapeStyle::Radial(gradient))
        .frame(80.0, 50.0)
}

fn shadowed() -> View {
    let shadow = Shadow {
        color: Color::new(0.0, 0.0, 0.0, 0.6),
        radius: 12.0,
        x: 4.0,
        y: 6.0,
        spread: 0.0,
    };

    Rectangle
        .fill(color(0.95, 0.95, 0.95))
        .frame(80.0, 50.0)
        .shadow(shadow)
}

fn blurred() -> View {
    Rectangle
        .fill(color(0.1, 0.6, 0.3))
        .frame(80.0, 50.0)
        .blur(6.0)
}

fn triangle() -> View {
    Shape::custom(
        |r| {
            let mut path = Path::new();

            path.move_to(Point::new(r.x + r.width / 2.0, r.y))
                .line_to(Point::new(r.max_x(), r.max_y()))
                .line_to(Point::new(r.x, r.max_y()))
                .close();

            path
        },
        FillRule::NonZero,
    )
    .fill(color(0.8, 0.3, 0.7))
    .frame(80.0, 50.0)
}

fn turned() -> View {
    Rectangle
        .fill(color(0.2, 0.5, 0.9))
        .frame(60.0, 36.0)
        .rotation_effect(25.0)
        .opacity(0.7)
        .frame(80.0, 50.0)
}

#[component]
fn Gallery() -> impl IntoView {
    gallery()
}

fn gallery() -> View {
    let row = |first: View, second: View, third: View| {
        HStack::new()
            .spacing(24.0)
            .children([first, second, third])
            .into_view()
    };

    VStack::new()
        .spacing(24.0)
        .children([
            row(linear(), radial(), shadowed()),
            row(blurred(), triangle(), turned()),
        ])
        .padding(32.0)
        .into_view()
}

fn fonts() -> Result<Fonts, JsValue> {
    let mut library = FontLibrary::new();

    for (bytes, weight) in [(REGULAR, 400), (BOLD, 700)] {
        let description = FontDescription {
            family: "System".into(),
            weight: Weight(weight),
            italic: false,
        };

        library
            .register(bytes, 0, description)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
    }

    Ok(Fonts::with_icons(library, "System"))
}

/// Runs the page in the element of the page with the id `mount`.
#[wasm_bindgen]
pub async fn start(mount: String) -> Result<(), JsValue> {
    let app = App::new();

    app.set_fonts(fonts()?);
    app.window(WindowDesc::new("Effects").size(420, 260), Gallery);

    app.into_inner()
        .run_web(&mount)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

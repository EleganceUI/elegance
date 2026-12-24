#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Effects gallery: frosted glass (backdrop blur), blur, color adjustments, blend modes, shadows
// (layered, spread, inner), gradients, 2D transforms (rotation, scale, skew, flip, affine matrix),
// and masks, laid out responsively with `TabView` and `HFlow`.

use std::process::ExitCode;

use eleganceui::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GalleryTab {
    All,
    GlassAndBlur,
    ColorAndBlend,
    ShadowsAndGradients,
    TransformsAndMasks,
}

// Something colorful to put effects over.
fn backdrop() -> impl IntoView {
    let colors = [0xFF5F6D, 0xFFC371, 0x47CF73, 0x3EA6FF, 0xA36BFF, 0xFF5F6D].map(Color::hex);
    elg! {
        ZStack {
            Rectangle().fill(AngularGradient::colors(colors))
            Circle().fill(Color::WHITE.with_opacity(0.85)).frame(70, 70).offset(-90, -30)
            Text("Elegance").font(Font::platform(44.0, .bold)).foreground_style(.black).offset(30, 30)
        }
    }
}

fn caption(content: impl IntoView, label: &str) -> impl IntoView {
    let content = content.into_view();
    elg! {
        VStack(spacing: 6) {
            { content }
            Text(label).font(.caption).foreground_style(.secondary)
        }
    }
}

fn section(title: &str, content: impl IntoView) -> impl IntoView {
    let content = content.into_view();
    elg! {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.headline)
            { content }
        }
        .frame(max_width: .infinity, alignment: .leading)
    }
}

fn materials() -> impl IntoView {
    // Frosted glass: one of the theme's glass tints (light in light mode, dark in dark mode) over a
    // backdrop blur with one of its radii.
    let items = [
        (ThemeColor::GlassUltraThin, ThemeBlur::Xl, "ultra thin"),
        (ThemeColor::GlassThin, ThemeBlur::Xl, "thin"),
        (ThemeColor::GlassRegular, ThemeBlur::Xl, "regular"),
        (ThemeColor::GlassThick, ThemeBlur::Xxl, "thick"),
        (ThemeColor::GlassUltraThick, ThemeBlur::Xxl, "ultra thick"),
    ];
    section(
        "Materials (backdrop blur)",
        elg! {
            ZStack {
                { backdrop() }
                HStack(spacing: 8) {
                    ForEach(items.to_vec(), id: |m| m.2) { m in
                        Text(m.2)
                            .font(.caption)
                            .padding(10)
                            .frame(max_width: .infinity, max_height: .infinity)
                            .background_in(m.0, RoundedRectangle(12))
                            .backdrop_blur_in(m.1, RoundedRectangle(12), |o| o.saturation(1.8).noise(0.02))
                    }
                }
                .padding(14)
            }
            .frame(max_width: .infinity, height: 140)
            .corner_radius(16)
        },
    )
}

fn blur() -> impl IntoView {
    let radius = State::new(6.0f32);
    section(
        "Blur",
        elg! {
            VStack(spacing: 8) {
                { backdrop() }
                    .frame(max_width: .infinity, height: 110)
                    .corner_radius(16)
                    .blur(radius)
                HStack(spacing: 12) {
                    Text("Radius: {radius:.0} pt").frame(width: 100, alignment: .leading)
                    Slider(radius, min: 0, max: 30)
                }
            }
        },
    )
}

fn tile() -> impl IntoView {
    elg! {
        ZStack {
            Circle().fill(LinearGradient::colors([Color::hex(0xFF8A5B), Color::hex(0x7B5BFF)]))
            Image("sparkle").font(Font::platform(26.0, .regular)).foreground_style(.white)
        }
        .frame(56, 56)
    }
}

fn color_adjustments() -> impl IntoView {
    section(
        "Color adjustments",
        elg! {
            HFlow(spacing: 14, line_spacing: 14) {
                { caption(tile(), "original") }
                { caption(tile().grayscale(1), "grayscale") }
                { caption(tile().sepia(1), "sepia") }
                { caption(tile().hue_rotation(120), "hue 120°") }
                { caption(tile().saturation(2.2), "saturation") }
                { caption(tile().contrast(1.8), "contrast") }
                { caption(tile().brightness(0.25), "brightness") }
                { caption(tile().color_invert(), "invert") }
                { caption(tile().color_multiply(Color::hex(0x47CF73)), "multiply") }
            }
        },
    )
}

fn blend_sample(mode: BlendMode, name: &str) -> impl IntoView {
    let background = LinearGradient::colors([Color::hex(0x3EA6FF), Color::hex(0xFFC371)])
        .from_to(UnitPoint::LEADING, UnitPoint::TRAILING);
    caption(
        elg! {
            ZStack {
                Rectangle().fill(background)
                Circle().fill(Color::hex(0xFF5F6D)).frame(38, 38).blend_mode(mode)
            }
            .frame(64, 52)
            .corner_radius(10)
        },
        name,
    )
}

fn blend_modes() -> impl IntoView {
    use BlendMode::*;
    section(
        "Blend modes",
        elg! {
            HFlow(spacing: 12, line_spacing: 12) {
                { blend_sample(Normal, "normal") }
                { blend_sample(Multiply, "multiply") }
                { blend_sample(Screen, "screen") }
                { blend_sample(Overlay, "overlay") }
                { blend_sample(Darken, "darken") }
                { blend_sample(Lighten, "lighten") }
                { blend_sample(ColorDodge, "dodge") }
                { blend_sample(ColorBurn, "burn") }
                { blend_sample(SoftLight, "soft light") }
                { blend_sample(Difference, "difference") }
                { blend_sample(Hue, "hue") }
                { blend_sample(Luminosity, "luminosity") }
            }
        },
    )
}

fn shadows() -> impl IntoView {
    let card = || elg! { RoundedRectangle(14).fill(.white).frame(84, 64) };
    section(
        "Shadows",
        elg! {
            HFlow(spacing: 22, line_spacing: 18) {
                {
                    caption(
                        card()
                            .shadow_with(|s| s.color(Color::BLACK.with_opacity(0.18)).radius(2).y(1))
                            .shadow_with(|s| s.color(Color::BLACK.with_opacity(0.14)).radius(24).y(12)),
                        "layered",
                    )
                }
                { caption(card().shadow_with(|s| s.color(Color::BLACK.with_opacity(0.3)).radius(12).y(14).spread(-6)), "negative spread") }
                { caption(card().shadow_with(|s| s.color(Color::hex(0x3EA6FF).with_opacity(0.9)).radius(18)), "glow") }
                { caption(RoundedRectangle(14).fill(Color::hex(0xE9ECF2)).frame(84, 64).inner_shadow_with(|s| s), "inner shadow") }
                {
                    caption(
                        Text("Pressed")
                            .font(Font::platform(28.0, .bold))
                            .foreground_style(Color::hex(0xD6DAE3))
                            .inner_shadow_with(|s| s.color(Color::BLACK.with_opacity(0.5)).radius(3).x(1).y(2)),
                        "inner shadow on text",
                    )
                }
            }
            .padding(18)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(Color::hex(0xF4F5F8), RoundedRectangle(16))
        },
    )
}

fn gradients() -> impl IntoView {
    let rainbow = [
        0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000,
    ]
    .map(Color::hex);
    section(
        "Gradients",
        elg! {
            HFlow(spacing: 16, line_spacing: 14) {
                { caption(Circle().fill(AngularGradient::colors(rainbow)).frame(64, 64), "angular") }
                {
                    caption(
                        Capsule().fill(EllipticalGradient::colors([Color::hex(0xFFE29F), Color::hex(0xFF719A)])).frame(110, 64),
                        "elliptical",
                    )
                }
                {
                    caption(
                        RoundedRectangle(14)
                            .fill(AngularGradient::colors([Color::hex(0x7B5BFF), Color::hex(0x3EA6FF)]).angles(-90.0, 90.0))
                            .frame(64, 64),
                        "angular, half turn",
                    )
                }
            }
        },
    )
}

fn transforms_and_masks() -> impl IntoView {
    let turned = State::new(false);
    let skewed = State::new(false);
    let warped = State::new(false);
    let fade = LinearGradient::colors([Color::BLACK, Color::CLEAR])
        .from_to(UnitPoint::LEADING, UnitPoint::TRAILING);
    section(
        "Transforms & masks",
        elg! {
            HFlow(spacing: 22, line_spacing: 18) {
                {
                    caption(
                        RoundedRectangle(12)
                            .fill(LinearGradient::colors([Color::hex(0x47CF73), Color::hex(0x3EA6FF)]))
                            .overlay(Text("Tap").foreground_style(.white))
                            .frame(64, 64)
                            .rotation_effect(move || if turned.get() { 135.0 } else { 15.0 })
                            .on_click(move |_| with_animation(Animation::spring(0.5, 0.825), move || turned.set(!turned.get()))),
                        "rotation_effect",
                    )
                }
                { caption(Text("Wide").font(Font::platform(28.0, .bold)).scale_effect_xy(1.6, 0.8), "scale_effect") }
                {
                    caption(
                        RoundedRectangle(12)
                            .fill(LinearGradient::colors([Color::hex(0xFF8A5B), Color::hex(0xFF5F6D)]))
                            .overlay(Text("Skew").foreground_style(.white))
                            .frame(68, 56)
                            .skew_x(move || if skewed.get() { -20.0 } else { 20.0 })
                            .on_click(move |_| with_animation(Animation::spring(0.45, 0.8), move || skewed.set(!skewed.get()))),
                        "skew_effect",
                    )
                }
                {
                    caption(
                        RoundedRectangle(12)
                            .fill(LinearGradient::colors([Color::hex(0x7B5BFF), Color::hex(0x3EA6FF)]))
                            .overlay(Text("Flip").foreground_style(.white))
                            .frame(64, 56)
                            .flip_horizontal(),
                        "flip_horizontal",
                    )
                }
                {
                    caption(
                        RoundedRectangle(12)
                            .fill(LinearGradient::colors([Color::hex(0xFFC371), Color::hex(0xFF5F6D)]))
                            .overlay(Text("2D").foreground_style(.white))
                            .frame(64, 56)
                            .transform_effect(move || {
                                if warped.get() {
                                    Transform2D::skew(-14.0, 6.0).rotated(10.0)
                                } else {
                                    Transform2D::skew(14.0, -6.0).rotated(-10.0)
                                }
                            })
                            .on_click(move |_| with_animation(Animation::smooth(0.35), move || warped.set(!warped.get()))),
                        "transform_effect",
                    )
                }
                { caption(backdrop().frame(150, 64).clipped().mask(fade), "gradient mask") }
                { caption(backdrop().frame(64, 64).clipped().mask(Image("heart").font(Font::platform(60.0, .regular))), "icon mask") }
                { caption(backdrop().frame(120, 64).clipped().compositing_group().opacity(0.4), "group opacity") }
            }
        },
    )
}

#[component]
fn TransformPlayground() -> impl IntoView {
    let rotation = State::new(0.0f32);
    let skew_x = State::new(12.0f32);
    let skew_y = State::new(0.0f32);
    let scale = State::new(1.0f32);
    let flip_h = State::new(false);
    let flip_v = State::new(false);

    let reset = move || {
        with_animation(Animation::smooth(0.25), || {
            rotation.set(0.0);
            skew_x.set(0.0);
            skew_y.set(0.0);
            scale.set(1.0);
            flip_h.set(false);
            flip_v.set(false);
        });
    };

    section(
        "Interactive 2D transform playground",
        elg! {
            HFlow(spacing: 24, line_spacing: 20) {
                ZStack {
                    RoundedRectangle(16)
                        .fill(LinearGradient::colors([Color::hex(0x3EA6FF), Color::hex(0x7B5BFF)]))
                        .overlay(
                            elg! {
                                VStack(spacing: 4) {
                                    Image("sparkle").font(Font::platform(24.0, .regular)).foreground_style(.white)
                                    Text("Transform2D").font(.headline).foreground_style(.white)
                                }
                            },
                        )
                        .frame(150, 96)
                        .transform_effect(move || {
                            let sx = scale.get() * if flip_h.get() { -1.0 } else { 1.0 };
                            let sy = scale.get() * if flip_v.get() { -1.0 } else { 1.0 };

                            Transform2D::scale(sx, sy)
                                .skewed(skew_x.get(), skew_y.get())
                                .rotated(rotation.get())
                        })
                }
                .frame(280, 180)
                .background_in(.surface, RoundedRectangle(14))
                .corner_radius(14)
                .overlay(Shape::rounded_rectangle(14.0).stroke_border(.outline, 1.0))

                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Text("Rotate: {rotation:.0}°").frame(width: 110, alignment: .leading)
                        Slider(rotation, min: -180, max: 180).frame(width: 200)
                    }
                    HStack(spacing: 10) {
                        Text("Skew X: {skew_x:.0}°").frame(width: 110, alignment: .leading)
                        Slider(skew_x, min: -45, max: 45).frame(width: 200)
                    }
                    HStack(spacing: 10) {
                        Text("Skew Y: {skew_y:.0}°").frame(width: 110, alignment: .leading)
                        Slider(skew_y, min: -45, max: 45).frame(width: 200)
                    }
                    HStack(spacing: 10) {
                        Text("Scale: {scale:.2}x").frame(width: 110, alignment: .leading)
                        Slider(scale, min: 0.5, max: 1.5).frame(width: 200)
                    }
                    HStack(spacing: 16) {
                        Toggle("Flip H", flip_h)
                        Toggle("Flip V", flip_v)
                        Button("Reset", reset).button_style(BorderedButtonStyle)
                    }
                }
            }
        },
    )
}

fn page(content: impl IntoView) -> impl IntoView {
    let content = content.into_view();
    elg! {
        ScrollView {
            { content }
                .padding(24)
                .frame(max_width: .infinity, alignment: .top_leading)
        }
    }
}

#[component]
fn Effects() -> impl IntoView {
    let tab = State::new(GalleryTab::All);

    elg! {
        TabView(tab) {
            Tab(GalleryTab::All, "All") {
                {
                    page(elg! {
                        VStack(alignment: .leading, spacing: 26) {
                            { materials() }
                            { blur() }
                            { color_adjustments() }
                            { blend_modes() }
                            { shadows() }
                            { gradients() }
                            { transforms_and_masks() }
                            TransformPlayground()
                        }
                    })
                }
            }
            Tab(GalleryTab::GlassAndBlur, "Glass & Blur") {
                {
                    page(elg! {
                        VStack(alignment: .leading, spacing: 26) {
                            { materials() }
                            { blur() }
                        }
                    })
                }
            }
            Tab(GalleryTab::ColorAndBlend, "Color & Blend") {
                {
                    page(elg! {
                        VStack(alignment: .leading, spacing: 26) {
                            { color_adjustments() }
                            { blend_modes() }
                        }
                    })
                }
            }
            Tab(GalleryTab::ShadowsAndGradients, "Shadows & Gradients") {
                {
                    page(elg! {
                        VStack(alignment: .leading, spacing: 26) {
                            { shadows() }
                            { gradients() }
                        }
                    })
                }
            }
            Tab(GalleryTab::TransformsAndMasks, "Transforms & Masks") {
                {
                    page(elg! {
                        VStack(alignment: .leading, spacing: 26) {
                            TransformPlayground()
                            { transforms_and_masks() }
                        }
                    })
                }
            }
        }
    }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(
            WindowDesc::new("Effects")
                .size(1040, 780)
                .min_size(480.0, 420.0),
            Effects,
        )
        .run()
}

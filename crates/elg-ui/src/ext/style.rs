//! The modifiers of how a view is drawn.

use crate::environment::environment_ext::environment_value;
use crate::ext::ModifierFn;
use crate::graphics::decoration::{
    BackdropOptions, BorderOptions, DecorationLayer, DecorationOptions, EdgeBorder, IntoMask,
    OutlineOptions, build_border_shape, build_outline_shape, decoration,
};
use crate::graphics::effects::{
    AnchorOptions, BlurOptions, ColorFilter, CornerRadiiOptions, Effects, HitTestTransformedKey,
    ShadowOptions, effect,
};
use crate::graphics::shapes::{IntoShape, Shape};
use crate::styles::redacted::{RedactedKey, RedactionStyleKey};
use crate::styles::theme::TintKey;
use crate::{IntoProp, IntoView, Number, Prop};
use elg_geometry::{Alignment, BorderWidth, CornerRadii, Edges, StrokeStyle, Transform2D};
use elg_paint::{BlendMode, Color, Shadow, ShapeStyle};

/// Backgrounds, borders, overlays and masks; clipping, shadows, filters and transforms; and the tint and the
/// redaction of the views inside.
#[crate::modifier_family(add_style)]
pub trait StyleExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_style(self, modifier: impl ModifierFn) -> Out;

    // Backgrounds, borders, overlays and masks.

    /// A view behind this one, sized to it and centred.
    fn background_view(self, view: impl IntoView) -> Out {
        self.background_aligned(view, Alignment::CENTER)
    }

    /// A view behind this one, sized to it and aligned.
    fn background_aligned(self, view: impl IntoView, alignment: impl Into<Alignment>) -> Out {
        let alignment = alignment.into();

        self.add_style(decoration(view, DecorationLayer::Behind, alignment))
    }

    /// A view behind this one, placed as `options` say: `.background_view(view, alignment: .top)`.
    fn background_view_with(
        self,
        view: impl IntoView,
        options: impl FnOnce(DecorationOptions) -> DecorationOptions,
    ) -> Out {
        let options = options(DecorationOptions::default());

        self.background_aligned(view, options.alignment)
    }

    /// A view in front of this one, placed as `options` say.
    fn overlay_with(
        self,
        view: impl IntoView,
        options: impl FnOnce(DecorationOptions) -> DecorationOptions,
    ) -> Out {
        let options = options(DecorationOptions::default());

        self.overlay_aligned(view, options.alignment)
    }

    /// A mask placed as `options` say.
    fn mask_with<Kind>(
        self,
        mask: impl IntoMask<Kind>,
        options: impl FnOnce(DecorationOptions) -> DecorationOptions,
    ) -> Out {
        let options = options(DecorationOptions::default());

        self.mask_aligned(mask.into_mask(), options.alignment)
    }

    /// A fill behind this view.
    fn background(self, style: impl IntoProp<ShapeStyle>) -> Out {
        self.background_view(Shape::rectangle().fill(style))
    }

    /// A fill in the shape behind this view.
    fn background_in(self, style: impl IntoProp<ShapeStyle>, shape: impl IntoShape) -> Out {
        self.background_view(shape.into_shape().fill(style))
    }

    /// A view in front of this one, sized to it and centred.
    fn overlay(self, view: impl IntoView) -> Out {
        self.overlay_aligned(view, Alignment::CENTER)
    }

    /// A view in front of this one, sized to it and aligned.
    fn overlay_aligned(self, view: impl IntoView, alignment: impl Into<Alignment>) -> Out {
        let alignment = alignment.into();

        self.add_style(decoration(view, DecorationLayer::InFront, alignment))
    }

    /// A line of `width` inside the edge of this view (logical points or [`BorderWidth::Hairline`]).
    /// Accepts solid colours and gradients.
    fn border(self, style: impl IntoProp<ShapeStyle>, width: impl IntoProp<BorderWidth>) -> Out {
        self.border_in(style, width, Shape::rectangle())
    }

    /// A crisp 1-physical-pixel border inside the edge of this view.
    fn hairline_border(self, style: impl IntoProp<ShapeStyle>) -> Out {
        self.border(style, BorderWidth::Hairline)
    }

    /// A line of `width` inside the edge of `shape` over this view (logical points or
    /// [`BorderWidth::Hairline`]).
    fn border_in(
        self,
        style: impl IntoProp<ShapeStyle>,
        width: impl IntoProp<BorderWidth>,
        shape: impl IntoShape,
    ) -> Out {
        self.overlay(shape.into_shape().stroke_border(style, width))
    }

    /// A border configured with `options`:
    /// `.border(.accent, 2, shape: RoundedRectangle(8), dash: [6.0, 4.0])` in `elg!`.
    fn border_with(
        self,
        style: impl IntoProp<ShapeStyle>,
        width: impl IntoProp<BorderWidth>,
        options: impl FnOnce(BorderOptions) -> BorderOptions,
    ) -> Out {
        let options = options(BorderOptions::default());
        let border = build_border_shape(style.into_prop(), Some(width.into_prop()), None, options);

        self.overlay(border)
    }

    /// A styled border (dashed, dotted, double, etc.) inside the edge of this view.
    fn border_styled(self, style: impl IntoProp<ShapeStyle>, stroke: StrokeStyle) -> Out {
        self.border_styled_in(style, stroke, Shape::rectangle())
    }

    /// A styled border inside the edge of `shape` over this view.
    fn border_styled_in(
        self,
        style: impl IntoProp<ShapeStyle>,
        stroke: StrokeStyle,
        shape: impl IntoShape,
    ) -> Out {
        self.overlay(shape.into_shape().stroke_border_styled(style, stroke))
    }

    /// A styled border configured with `options`:
    /// `.border_styled(.accent, StrokeStyle::dashed(2.0, 6.0, 4.0), corner_radius: 8)` in `elg!`.
    fn border_styled_with(
        self,
        style: impl IntoProp<ShapeStyle>,
        stroke: StrokeStyle,
        options: impl FnOnce(BorderOptions) -> BorderOptions,
    ) -> Out {
        let options = options(BorderOptions::default());
        let border = build_border_shape(style.into_prop(), None, Some(stroke), options);

        self.overlay(border)
    }

    /// An outline of `width` drawn outside this view's bounds without shifting layout.
    fn outline(self, style: impl IntoProp<ShapeStyle>, width: impl IntoProp<BorderWidth>) -> Out {
        self.outline_with(style, width, |options| options)
    }

    /// An outline configured with `options`:
    /// `.outline(.accent, 2, offset: 4, corner_radius: 8)` in `elg!`.
    fn outline_with(
        self,
        style: impl IntoProp<ShapeStyle>,
        width: impl IntoProp<BorderWidth>,
        options: impl FnOnce(OutlineOptions) -> OutlineOptions,
    ) -> Out {
        let options = options(OutlineOptions::default());
        let ring = build_outline_shape(style.into_prop(), Some(width.into_prop()), None, options);

        self.add_style(decoration(
            ring,
            DecorationLayer::Outline,
            Alignment::CENTER,
        ))
    }

    /// A styled outline drawn outside this view's bounds without shifting layout.
    fn outline_styled(self, style: impl IntoProp<ShapeStyle>, stroke: StrokeStyle) -> Out {
        self.outline_styled_with(style, stroke, |options| options)
    }

    /// A styled outline configured with `options`:
    /// `.outline_styled(.accent, StrokeStyle::dashed(2.0, 6.0, 4.0), offset: 4)` in `elg!`.
    fn outline_styled_with(
        self,
        style: impl IntoProp<ShapeStyle>,
        stroke: StrokeStyle,
        options: impl FnOnce(OutlineOptions) -> OutlineOptions,
    ) -> Out {
        let options = options(OutlineOptions::default());
        let ring = build_outline_shape(style.into_prop(), None, Some(stroke), options);

        self.add_style(decoration(
            ring,
            DecorationLayer::Outline,
            Alignment::CENTER,
        ))
    }

    /// Draws borders along the selected `edges` inside this view's bounds without overlapping at
    /// corners. Supports solid colours, gradients, and [`BorderWidth::Hairline`] (1 physical pixel).
    fn border_edges(
        self,
        edges: impl Into<Edges>,
        style: impl IntoProp<ShapeStyle>,
        width: impl IntoProp<BorderWidth>,
    ) -> Out {
        self.overlay(EdgeBorder {
            edges: edges.into(),
            style: style.into_prop(),
            width: width.into_prop(),
        })
    }

    /// Draws crisp 1-physical-pixel hairline borders along the selected `edges` inside this view's
    /// bounds.
    fn hairline_border_edges(
        self,
        edges: impl Into<Edges>,
        style: impl IntoProp<ShapeStyle>,
    ) -> Out {
        self.border_edges(edges, style, BorderWidth::Hairline)
    }

    /// Shows this view only where `mask` is opaque. A view is sized to this one and centred; a
    /// colour or gradient fills its frame, so one from black to clear fades it out.
    fn mask<Kind>(self, mask: impl IntoMask<Kind>) -> Out {
        self.mask_aligned(mask.into_mask(), Alignment::CENTER)
    }

    /// Shows this view only where `mask`, sized to it and aligned, is opaque.
    fn mask_aligned(self, mask: impl IntoView, alignment: impl Into<Alignment>) -> Out {
        let alignment = alignment.into();

        self.add_style(decoration(mask, DecorationLayer::Mask, alignment))
    }

    // What is behind the view.

    /// A blurred copy of what is behind this view, in its frame and behind it, `radius` points
    /// soft: what a tint behind the view lets through. Where the window is drawn with fewer effects
    /// it is the background colour of the theme instead.
    fn backdrop_blur(self, radius: impl IntoProp<f32>) -> Out {
        self.backdrop_blur_with(radius, |options| options)
    }

    /// The same, with the adjustments that `options` makes to the defaults: `.backdrop_blur(30,
    /// saturation: 1.8)` in `elg!`.
    fn backdrop_blur_with(
        self,
        radius: impl IntoProp<f32>,
        options: impl FnOnce(BackdropOptions) -> BackdropOptions,
    ) -> Out {
        self.backdrop_blur_in(radius, Shape::rectangle(), options)
    }

    /// The same in the shape given.
    fn backdrop_blur_in(
        self,
        radius: impl IntoProp<f32>,
        shape: impl IntoShape,
        options: impl FnOnce(BackdropOptions) -> BackdropOptions,
    ) -> Out {
        let options = options(BackdropOptions::default());
        let radius: Prop<f32> = radius.into_prop();
        let style = Prop::from_environment(move |environment| {
            ShapeStyle::Backdrop(elg_paint::BackdropFill {
                blur: radius.get(environment),
                saturation: options.saturation.get(environment),
                brightness: options.brightness.get(environment),
                noise: options.noise.get(environment),
                tint: environment.color(crate::styles::theme::ThemeColor::Background),
            })
        });

        self.background_in(style, shape)
    }

    // Clipping, shadows, colors and transforms.

    /// Draws and takes hits only inside `shape`, which fills the view's bounds.
    fn clip_shape(self, shape: impl IntoShape) -> Out {
        self.add_style(effect(Effects {
            clip_shape: Some(shape.into_shape()),
            ..Effects::default()
        }))
    }

    /// Clips to the bounds.
    fn clipped(self) -> Out {
        self.clip_shape(crate::graphics::shapes::Rectangle)
    }

    /// Clips to a rounded rectangle with a uniform radius, per-corner [`CornerRadii`], or a
    /// reactive prop producing either.
    fn corner_radius(self, radii: impl IntoProp<CornerRadii>) -> Out {
        self.add_style(effect(Effects {
            corner_radii: Some(radii.into_prop()),
            ..Effects::default()
        }))
    }

    /// Clips to a rounded rectangle with per-corner radii (or a uniform radius / reactive prop).
    fn corner_radii(self, radii: impl IntoProp<CornerRadii>) -> Out {
        self.corner_radius(radii)
    }

    /// Clips to a rounded rectangle with the corners that `options` round:
    /// `.corner_radii(top_left: 12, top_right: 12)`.
    fn corner_radii_with(
        self,
        options: impl FnOnce(CornerRadiiOptions) -> CornerRadiiOptions,
    ) -> Out {
        self.corner_radius(options(CornerRadiiOptions::default()).into_prop())
    }

    /// Clips to a rounded rectangle with continuous (squircle) corner smoothing.
    fn continuous_corner_radius(self, radius: impl Number) -> Out {
        let radius = radius.to_f32();
        self.clip_shape(Shape::continuous_rounded_rectangle(radius))
    }

    /// Takes hits where `shape`, which fills the view's bounds, is instead of where the content
    /// draws.
    fn content_shape(self, shape: impl IntoShape) -> Out {
        self.add_style(effect(Effects {
            content_shape: Some(shape.into_shape()),
            ..Effects::default()
        }))
    }

    /// With false, the view and everything in it ignore the pointer.
    fn allows_hit_testing(self, allows: bool) -> Out {
        self.add_style(effect(Effects {
            ignores_hits: !allows,
            ..Effects::default()
        }))
    }

    /// Moves what is drawn, and where it is hit, without moving the layout.
    fn offset(self, x: impl IntoProp<f32>, y: impl IntoProp<f32>) -> Out {
        self.add_style(effect(Effects {
            offset: Some((x.into_prop(), y.into_prop())),
            ..Effects::default()
        }))
    }

    /// Fades the view and what it draws, 0 to 1.
    fn opacity(self, opacity: impl IntoProp<f32>) -> Out {
        self.add_style(effect(Effects {
            opacity: Some(opacity.into_prop()),
            ..Effects::default()
        }))
    }

    /// A shadow as `options` say, from the default one: `.shadow(radius: 4, y: 2)`.
    fn shadow_with(self, options: impl FnOnce(ShadowOptions) -> ShadowOptions) -> Out {
        self.shadow(options(ShadowOptions::default()).shadow)
    }

    /// An inner shadow as `options` say, from the default one.
    fn inner_shadow_with(self, options: impl FnOnce(ShadowOptions) -> ShadowOptions) -> Out {
        self.inner_shadow(options(ShadowOptions::default()).shadow)
    }

    /// A shadow of the shape of what the view draws. Accepts a static [`Shadow`], a theme
    /// [`ShadowToken`](crate::ShadowToken), or any reactive prop, and glides smoothly when
    /// animated.
    fn shadow(self, shadow: impl IntoProp<Shadow>) -> Out {
        self.add_style(effect(Effects {
            shadow: Some(shadow.into_prop()),
            ..Effects::default()
        }))
    }

    /// A shadow inside the shape of what the view draws, from its edges inward. Accepts a static
    /// [`Shadow`], a theme [`ShadowToken`](crate::ShadowToken), or any reactive prop, and glides
    /// smoothly when animated.
    fn inner_shadow(self, shadow: impl IntoProp<Shadow>) -> Out {
        self.add_style(effect(Effects {
            inner_shadow: Some(shadow.into_prop()),
            ..Effects::default()
        }))
    }

    /// Blurs what the view draws with a Gaussian of `radius` points.
    fn blur(self, radius: impl IntoProp<f32>) -> Out {
        self.blur_with(radius, |options| options)
    }

    /// The same, with options on how the edges are blurred.
    fn blur_with(
        self,
        radius: impl IntoProp<f32>,
        options: impl FnOnce(BlurOptions) -> BlurOptions,
    ) -> Out {
        self.add_style(effect(Effects {
            blur: Some((radius.into_prop(), options(BlurOptions::default()).opaque)),
            ..Effects::default()
        }))
    }

    /// Adjusts the colours of what the view draws.
    fn color_filter(self, filter: ColorFilter) -> Out {
        self.add_style(effect(Effects {
            color_filter: Some(filter),
            ..Effects::default()
        }))
    }

    /// Adds `amount` to each colour: -1 is black, 0 unchanged, 1 white.
    fn brightness(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Brightness(amount.into_prop()))
    }

    /// 0 is flat gray, 1 unchanged, more is more contrast.
    fn contrast(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Contrast(amount.into_prop()))
    }

    /// 0 is gray, 1 unchanged, more is more vivid.
    fn saturation(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Saturation(amount.into_prop()))
    }

    /// 0 is unchanged, 1 fully gray.
    fn grayscale(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Grayscale(amount.into_prop()))
    }

    /// Turns each hue around the colour wheel by `degrees`.
    fn hue_rotation(self, degrees: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::HueRotation(degrees.into_prop()))
    }

    /// 0 is unchanged, 1 fully sepia.
    fn sepia(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Sepia(amount.into_prop()))
    }

    /// Inverts the colours.
    fn color_invert(self) -> Out {
        self.color_invert_amount(1.0)
    }

    /// Inverts the colours by `amount`: 0 is unchanged, 1 inverted.
    fn color_invert_amount(self, amount: impl IntoProp<f32>) -> Out {
        self.color_filter(ColorFilter::Invert(amount.into_prop()))
    }

    /// Multiplies every pixel, its alpha too, by `color`: tints what is white and darkens the
    /// rest.
    fn color_multiply(self, color: impl IntoProp<Color>) -> Out {
        self.color_filter(ColorFilter::Multiply(color.into_prop()))
    }

    /// Makes brightness opacity: white stays and black goes.
    fn luminance_to_alpha(self) -> Out {
        self.color_filter(ColorFilter::LuminanceToAlpha)
    }

    /// How what the view draws combines with what is behind it.
    fn blend_mode(self, mode: impl Into<BlendMode>) -> Out {
        self.add_style(effect(Effects {
            blend_mode: Some(mode.into()),
            ..Effects::default()
        }))
    }

    /// Draws what is inside as one image first, and combines that: blend modes inside blend with
    /// each other only.
    fn compositing_group(self) -> Out {
        self.add_style(effect(Effects {
            compositing_group: true,
            ..Effects::default()
        }))
    }

    /// Turns what the view draws by `degrees` clockwise about its centre, without changing its
    /// layout or where it is hit.
    fn rotation_effect(self, degrees: impl IntoProp<f32>) -> Out {
        self.rotation_effect_with(degrees, |options| options)
    }

    /// The same, about the point `options` say.
    fn rotation_effect_with(
        self,
        degrees: impl IntoProp<f32>,
        options: impl FnOnce(AnchorOptions) -> AnchorOptions,
    ) -> Out {
        let options = options(AnchorOptions::default());

        self.add_style(effect(Effects {
            rotation: Some(degrees.into_prop()),
            anchor: options.anchor,
            hit_test_transformed: options.hit_test_transformed,
            ..Effects::default()
        }))
    }

    /// Scales what the view draws by `scale` on both axes about its centre, without changing its
    /// layout or where it is hit. 0 draws nothing.
    fn scale_effect(self, scale: impl IntoProp<f32>) -> Out {
        self.scale_effect_with(scale, |options| options)
    }

    /// The same, about the point `options` say.
    fn scale_effect_with(
        self,
        scale: impl IntoProp<f32>,
        options: impl FnOnce(AnchorOptions) -> AnchorOptions,
    ) -> Out {
        let scale = scale.into_prop();

        self.scale_effect_xy_with(scale.clone(), scale, options)
    }

    /// Scales by `x` across and `y` down.
    fn scale_effect_xy(self, x: impl IntoProp<f32>, y: impl IntoProp<f32>) -> Out {
        self.scale_effect_xy_with(x, y, |options| options)
    }

    fn scale_effect_xy_with(
        self,
        x: impl IntoProp<f32>,
        y: impl IntoProp<f32>,
        options: impl FnOnce(AnchorOptions) -> AnchorOptions,
    ) -> Out {
        let options = options(AnchorOptions::default());

        self.add_style(effect(Effects {
            scale: Some((x.into_prop(), y.into_prop())),
            anchor: options.anchor,
            hit_test_transformed: options.hit_test_transformed,
            ..Effects::default()
        }))
    }

    /// Skews (shears) what the view draws by `x_degrees` horizontally and `y_degrees` vertically
    /// about its centre, without changing its layout or where it is hit.
    fn skew_effect(self, x_degrees: impl IntoProp<f32>, y_degrees: impl IntoProp<f32>) -> Out {
        self.skew_effect_with(x_degrees, y_degrees, |options| options)
    }

    /// The same, about the point `options` say.
    fn skew_effect_with(
        self,
        x_degrees: impl IntoProp<f32>,
        y_degrees: impl IntoProp<f32>,
        options: impl FnOnce(AnchorOptions) -> AnchorOptions,
    ) -> Out {
        let options = options(AnchorOptions::default());

        self.add_style(effect(Effects {
            skew: Some((x_degrees.into_prop(), y_degrees.into_prop())),
            anchor: options.anchor,
            hit_test_transformed: options.hit_test_transformed,
            ..Effects::default()
        }))
    }

    /// Skews what the view draws horizontally by `degrees` about its centre.
    fn skew_x(self, degrees: impl IntoProp<f32>) -> Out {
        self.skew_effect(degrees, 0.0)
    }

    /// Skews what the view draws vertically by `degrees` about its centre.
    fn skew_y(self, degrees: impl IntoProp<f32>) -> Out {
        self.skew_effect(0.0, degrees)
    }

    /// Mirrors what the view draws horizontally about its centre.
    fn flip_horizontal(self) -> Out {
        self.scale_effect_xy(-1.0, 1.0)
    }

    /// Mirrors what the view draws vertically about its centre.
    fn flip_vertical(self) -> Out {
        self.scale_effect_xy(1.0, -1.0)
    }

    /// Applies a 2D affine `transform` to what the view draws about its centre, without changing
    /// its layout or where it is hit.
    fn transform_effect(self, transform: impl IntoProp<Transform2D>) -> Out {
        self.transform_effect_with(transform, |options| options)
    }

    /// The same, about the point `options` say.
    fn transform_effect_with(
        self,
        transform: impl IntoProp<Transform2D>,
        options: impl FnOnce(AnchorOptions) -> AnchorOptions,
    ) -> Out {
        let options = options(AnchorOptions::default());

        self.add_style(effect(Effects {
            transform: Some(transform.into_prop()),
            anchor: options.anchor,
            hit_test_transformed: options.hit_test_transformed,
            ..Effects::default()
        }))
    }

    /// Enables or disables transform-aware hit testing for transformed views in this subtree.
    ///
    /// When enabled, pointer coordinates are mapped through the inverse layer transform before hit
    /// testing and delivering pointer events to descendants.
    fn hit_test_transformed(self, enabled: impl IntoProp<bool>) -> Out {
        self.add_style(environment_value::<HitTestTransformedKey>(enabled))
    }

    // Colors that the views inside take.

    /// The accent colour of the controls inside, which is the accent of the theme unless set.
    fn tint(self, color: impl IntoProp<Color>) -> Out {
        self.add_style(environment_value::<TintKey>(color))
    }

    /// Renders text and standard controls inside this view as rounded skeleton placeholders while
    /// `redacted` is true, preserving their measured layout and disabling interaction.
    fn redacted(self, redacted: impl IntoProp<bool>) -> Out {
        self.add_style(environment_value::<RedactedKey>(redacted))
    }

    /// Opts this view and its descendants out of an enclosing [`redacted`](Self::redacted)
    /// modifier so they render normally.
    fn unredacted(self) -> Out {
        self.redacted(false)
    }

    /// Sets the fill style (colour or gradient) used by redacted placeholders inside this view.
    fn redaction_style(self, style: impl IntoProp<ShapeStyle>) -> Out {
        self.add_style(environment_value::<RedactionStyleKey>(style))
    }
}

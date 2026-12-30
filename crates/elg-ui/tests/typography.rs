//! Core typography controls in `elg-ui`: line spacing, line height, tracking, OpenType features,
//! truncation modes, direct `Text` styling, environment inheritance, and `HStack` text baseline
//! alignment.

mod common;

use common::environment_with_fonts;
use elg_geometry::{Point, ProposedSize, Rect, Size, StrokeStyle, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, flush_effects};
use elg_render::display::{Command, GlyphRun, RectCommand};
use elg_text::FontLibrary;
use elg_ui::{
    AccessibilityExt, Button, EnvironmentValues, Font, FontFeature, Fonts, FontsKey, HStack,
    IntoView, LayoutExt, Mount, Placement, Rectangle, StyleExt, Text, TextDecorationOptions,
    TextExt, ThemeColor, TreeRef, TruncationMode, VStack, View, Weight,
};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

struct Shown {
    tree: TreeRef,
    mount: Mount,
}

impl Shown {
    fn new(view: &View, environment: EnvironmentValues) -> Self {
        let tree = TreeRef::new();
        let mount = Mount::new(&tree, view, environment);

        Self { tree, mount }
    }

    fn size(&self, width: Option<f32>) -> Size {
        self.tree.size_that_fits(
            self.mount.root(),
            ProposedSize {
                width,
                height: None,
            },
        )
    }

    fn place_and_paint(&self, width: Option<f32>) -> Vec<Command> {
        let proposal = ProposedSize {
            width,
            height: None,
        };

        self.tree.size_that_fits(self.mount.root(), proposal);
        self.tree
            .place(self.mount.root(), Point::default(), proposal);

        self.tree.paint(self.mount.root(), 1.0).commands
    }
}

fn glyph_runs(commands: &[Command]) -> Vec<&GlyphRun> {
    let mut out = Vec::new();
    for cmd in commands {
        match cmd {
            Command::Glyphs(run) => out.push(run),
            Command::Clip(clip) => out.extend(glyph_runs(&clip.children)),
            Command::Scroll(scroll) => out.extend(glyph_runs(&scroll.children)),
            Command::Layer(layer) => out.extend(glyph_runs(&layer.children)),
            _ => {}
        }
    }
    out
}

fn rect_commands(commands: &[Command]) -> Vec<&RectCommand> {
    let mut out = Vec::new();
    for cmd in commands {
        match cmd {
            Command::Rect(rect) => out.push(rect),
            Command::Clip(clip) => out.extend(rect_commands(&clip.children)),
            Command::Scroll(scroll) => out.extend(rect_commands(&scroll.children)),
            Command::Layer(layer) => out.extend(rect_commands(&layer.children)),
            _ => {}
        }
    }
    out
}

fn environment_with_bundled_fonts() -> EnvironmentValues {
    let fonts = Fonts::bundled(FontLibrary::new(), None);
    let mut env = EnvironmentValues::new();
    env.set::<FontsKey>(Some(fonts));
    env
}

#[test]
fn direct_text_modifiers_apply_line_spacing_line_height_tracking_and_decorations_reactively() {
    let env = environment_with_fonts();
    let spacing = State::new(0.0_f32);
    let tracking = State::new(0.0_f32);
    let underlined = State::new(false);
    let struck = State::new(false);

    let view = Text::new("Alpha\nBeta")
        .line_spacing(spacing)
        .tracking(tracking)
        .underline(underlined)
        .strikethrough(struck)
        .into_view();

    let shown = Shown::new(&view, env);
    let base = shown.size(None);
    let base_cmds = shown.place_and_paint(None);
    assert!(rect_commands(&base_cmds).is_empty());

    // Reactive line spacing adds 12pt between the two lines.
    spacing.set(12.0);
    flush_effects();
    let spaced = shown.size(None);
    assert!(
        near(spaced.height, base.height + 12.0),
        "{base:?} -> {spaced:?}"
    );

    // Reactive tracking widens "Alpha" (5 chars => 4 gaps of 3pt = +12pt).
    tracking.set(3.0);
    flush_effects();
    let tracked = shown.size(None);
    assert!(
        near(tracked.width, base.width + 12.0),
        "{base:?} -> {tracked:?}"
    );

    // Reactive underline and strikethrough emit 2 rules per line (4 total).
    underlined.set(true);
    struck.set(true);
    flush_effects();
    let decorated_cmds = shown.place_and_paint(None);
    assert_eq!(rect_commands(&decorated_cmds).len(), 4);
}

#[test]
fn explicit_line_height_and_multiple_apply_on_text_and_inherit_via_text_ext() {
    let env = environment_with_fonts();
    let natural = Shown::new(&Text::new("One\nTwo").into_view(), env.clone()).size(None);

    let exact_view = VStack::new()
        .spacing(0.0)
        .child(Text::new("One\nTwo"))
        .into_view()
        .line_height(32.0);
    let exact = Shown::new(&exact_view, env.clone()).size(None);
    assert!(near(exact.height, 64.0), "{exact:?}");

    // Inner `line_height_multiple` overrides outer `line_height`.
    let overridden = VStack::new()
        .spacing(0.0)
        .child(Text::new("One\nTwo").line_height_multiple(1.5))
        .into_view()
        .line_height(32.0);
    let mult = Shown::new(&overridden, env).size(None);
    assert!(
        near(mult.height, natural.height * 1.5),
        "{natural:?} -> {mult:?}"
    );
}

#[test]
fn monospaced_digits_equalizes_digit_widths_on_bundled_inter_and_inherits_from_font_ext() {
    let env = environment_with_bundled_fonts();

    let ones_prop = Shown::new(
        &Text::new("1111")
            .font(Font::inter(16.0, Weight::Regular))
            .into_view(),
        env.clone(),
    )
    .size(None);
    let eights_prop = Shown::new(
        &Text::new("8888")
            .font(Font::inter(16.0, Weight::Regular))
            .into_view(),
        env.clone(),
    )
    .size(None);
    assert!(
        (ones_prop.width - eights_prop.width).abs() > 1.0,
        "proportional Inter digits should differ in width: {ones_prop:?} vs {eights_prop:?}"
    );

    // Direct `.monospaced_digits()` on Text.
    let ones_tab = Shown::new(
        &Text::new("1111")
            .font(Font::inter(16.0, Weight::Regular))
            .monospaced_digits()
            .into_view(),
        env.clone(),
    )
    .size(None);
    let eights_tab = Shown::new(
        &Text::new("8888")
            .font(Font::inter(16.0, Weight::Regular))
            .monospaced_digits()
            .into_view(),
        env.clone(),
    )
    .size(None);
    assert!(
        near(ones_tab.width, eights_tab.width),
        "tabular digits should match: {ones_tab:?} vs {eights_tab:?}"
    );

    // Environment-inherited `.monospaced_digits()` via `TextExt` on a container.
    let inherited_ones = Shown::new(
        &VStack::new()
            .child(Text::new("1111"))
            .into_view()
            .font(Font::inter(16.0, Weight::Regular))
            .monospaced_digits(),
        env.clone(),
    )
    .size(None);
    let inherited_eights = Shown::new(
        &VStack::new()
            .child(Text::new("8888"))
            .into_view()
            .font(Font::inter(16.0, Weight::Regular))
            .monospaced_digits(),
        env,
    )
    .size(None);
    assert!(near(inherited_ones.width, inherited_eights.width));
}

#[test]
fn a_text_with_others_in_it_takes_typography_modifiers_and_each_its_own_features() {
    let env = environment_with_bundled_fonts();
    let plain = Shown::new(
        &Text::new("")
            .child(Text::new("1111\n8888"))
            .font(Font::inter(16.0, Weight::Regular))
            .into_view(),
        env.clone(),
    )
    .size(None);

    let styled = Shown::new(
        &Text::new("")
            .child(Text::new("1111").monospaced_digits())
            .child(Text::new("\n"))
            .child(Text::new("8888").font_feature(FontFeature::TABULAR_FIGURES))
            .font(Font::inter(16.0, Weight::Regular))
            .line_spacing(10.0)
            .tracking(2.0)
            .underline(true)
            .into_view(),
        env,
    );

    let size = styled.size(None);
    assert!(
        near(size.height, plain.height + 10.0),
        "{plain:?} -> {size:?}"
    );
    let cmds = styled.place_and_paint(None);
    // Whole-text underline applies to both lines.
    assert_eq!(rect_commands(&cmds).len(), 2);
}

#[test]
fn an_underline_takes_a_color_of_the_theme_and_a_style_and_goes_for_the_texts_inside() {
    let env = environment_with_bundled_fonts();
    let danger = env.color(ThemeColor::Danger);
    let shows = State::new(true);
    let fills = |view: View| {
        let shown = Shown::new(&view, env.clone());
        let painted = shown.place_and_paint(None);

        rect_commands(&painted)
            .iter()
            .map(|rect| (rect.fill.clone(), rect.rect.height))
            .collect::<Vec<_>>()
    };
    let line = |options: TextDecorationOptions| {
        options
            .color(ThemeColor::Danger)
            .style(StrokeStyle::solid(2.0))
    };
    let drawn = [(ShapeStyle::Color(danger), 2.0)];

    assert_eq!(
        fills(Text::new("a").underline_with(shows, line).into_view()),
        drawn
    );
    assert_eq!(
        fills(Text::new("a").strikethrough_with(true, line).into_view()),
        drawn
    );
    // By the environment, as for a view with texts in it.
    assert_eq!(
        fills(Text::new("a").into_view().underline_with(true, line)),
        drawn
    );

    // A part of a text has its own, and the rest that of the text.
    let parts = fills(
        Text::new("")
            .child(Text::new("a").underline_with(true, line))
            .child(Text::new("b"))
            .underline(true)
            .into_view(),
    );

    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], drawn[0]);
    assert_eq!(parts[1].1, 1.0);

    shows.set(false);
    assert!(fills(Text::new("a").underline_with(shows, line).into_view()).is_empty());
}

#[test]
fn truncation_mode_switches_reactively_between_tail_middle_and_head() {
    let env = environment_with_fonts();
    let mode = State::new(TruncationMode::Tail);
    let view = Text::new("START_0123456789_MIDDLE_9876543210_END.rs")
        .line_limit(1)
        .truncation_mode(mode)
        .into_view();

    let shown = Shown::new(&view, env);
    let tail_cmds = shown.place_and_paint(Some(95.0));
    let tail_glyphs = &glyph_runs(&tail_cmds)[0].glyphs;

    mode.set(TruncationMode::Head);
    flush_effects();
    let head_cmds = shown.place_and_paint(Some(95.0));
    let head_glyphs = &glyph_runs(&head_cmds)[0].glyphs;

    mode.set(TruncationMode::Middle);
    flush_effects();
    let mid_cmds = shown.place_and_paint(Some(95.0));
    let mid_glyphs = &glyph_runs(&mid_cmds)[0].glyphs;

    // `GlyphRun::from_layout_with` emits `line.glyphs` followed by `line.ellipsis`:
    // - Tail: text starts at x = 0, ellipsis sits at the trailing edge.
    // - Head: ellipsis sits at x = 0, text starts strictly right of 0.
    // - Middle: text starts at x = 0, ellipsis sits strictly between the first and last text glyphs.
    assert!(near(tail_glyphs[0].x, 0.0));
    assert!(tail_glyphs.last().unwrap().x > tail_glyphs[0].x);

    assert!(head_glyphs[0].x > 0.0, "{head_glyphs:?}");
    assert!(near(head_glyphs.last().unwrap().x, 0.0), "{head_glyphs:?}");
    assert_ne!(head_glyphs[0].glyph, tail_glyphs[0].glyph);

    let mid_ellipsis_x = mid_glyphs.last().unwrap().x;
    let mid_last_text_x = mid_glyphs[mid_glyphs.len() - 2].x;
    assert!(near(mid_glyphs[0].x, 0.0));
    assert_eq!(mid_glyphs[0].glyph, tail_glyphs[0].glyph);
    assert!(
        mid_ellipsis_x > mid_glyphs[0].x && mid_ellipsis_x < mid_last_text_x,
        "middle ellipsis {mid_ellipsis_x} should lie between start and end {mid_last_text_x}"
    );
}

#[test]
fn hstack_first_and_last_text_baseline_align_mixed_sizes_multiline_wrappers_and_fallback() {
    let env = environment_with_fonts();

    // 1. Mixed font sizes (`32pt` + `12pt`) share the exact same baseline y.
    let price_row = HStack::new()
        .alignment(VerticalAlignment::FirstTextBaseline)
        .spacing(4.0)
        .child(Text::new("$29").font(Font::platform(32.0, Weight::Bold)))
        .child(Text::new("/mo").font(Font::platform(12.0, Weight::Regular)))
        .into_view();

    let shown = Shown::new(&price_row, env.clone());
    let cmds = shown.place_and_paint(None);
    let runs = glyph_runs(&cmds);
    assert_eq!(runs.len(), 2);
    let y_big = runs[0].glyphs[0].y;
    let y_small = runs[1].glyphs[0].y;
    assert!(
        (y_big - y_small).abs() <= 1.0,
        "mixed font sizes should align on the same baseline: big={y_big}, small={y_small}"
    );

    // 2. Multi-line text distinguishes FirstTextBaseline vs LastTextBaseline.
    let multi_first = HStack::new()
        .alignment(VerticalAlignment::FirstTextBaseline)
        .child(Text::new("Title").font(Font::platform(30.0, Weight::Bold)))
        .child(Text::new("line one\nline two").font(Font::platform(12.0, Weight::Regular)))
        .into_view();
    let multi_last = HStack::new()
        .alignment(VerticalAlignment::LastTextBaseline)
        .child(Text::new("Title").font(Font::platform(30.0, Weight::Bold)))
        .child(Text::new("line one\nline two").font(Font::platform(12.0, Weight::Regular)))
        .into_view();

    let first_shown = Shown::new(&multi_first, env.clone());
    let last_shown = Shown::new(&multi_last, env.clone());

    let first_cmds = first_shown.place_and_paint(None);
    let first_runs = glyph_runs(&first_cmds);
    let title_y_first = first_runs[0].glyphs[0].y;
    let line1_y_first = first_runs[1].glyphs[0].y;
    assert!((title_y_first - line1_y_first).abs() <= 1.0);

    let last_cmds = last_shown.place_and_paint(None);
    let last_runs = glyph_runs(&last_cmds);
    let title_y_last = last_runs[0].glyphs[0].y;
    let line2_y_last = last_runs[1].glyphs.last().unwrap().y;
    assert!((title_y_last - line2_y_last).abs() <= 1.0);
    assert!(
        first_shown.size(None).height > last_shown.size(None).height,
        "first-baseline stack extends downward with the second line"
    );

    // 3. Baseline propagates through padding, background, opacity, accessibility, and Button.
    let wrapped = HStack::new()
        .alignment(VerticalAlignment::FirstTextBaseline)
        .child(
            Text::new("Big")
                .font(Font::platform(28.0, Weight::Regular))
                .into_view()
                .padding_with(|p| p.top(6.0))
                .background(Color::CLEAR)
                .opacity(0.9)
                .accessibility_label("big"),
        )
        .child(Button::new("Small", || {}))
        .into_view();

    let wrapped_shown = Shown::new(&wrapped, env.clone());
    let wrapped_cmds = wrapped_shown.place_and_paint(None);
    let wrapped_runs = glyph_runs(&wrapped_cmds);
    assert!(wrapped_runs.len() >= 2);
    assert!(
        (wrapped_runs[0].glyphs[0].y - wrapped_runs[1].glyphs[0].y).abs() <= 1.0,
        "baselines through padding + wrappers + Button should align: {} vs {}",
        wrapped_runs[0].glyphs[0].y,
        wrapped_runs[1].glyphs[0].y
    );

    // 4. Non-text child (`Rectangle`) falls back to aligning its bottom edge with the baseline.
    let fallback = HStack::new()
        .alignment(VerticalAlignment::FirstTextBaseline)
        .child(Text::new("Label").font(Font::platform(24.0, Weight::Regular)))
        .child(Rectangle.into_view().frame(10.0, 10.0))
        .into_view();

    let fb_shown = Shown::new(&fallback, env);
    let fb_cmds = fb_shown.place_and_paint(None);
    let label_baseline = glyph_runs(&fb_cmds)[0].glyphs[0].y;
    let rect = rect_commands(&fb_cmds)[0].rect;
    assert!(
        (rect.max_y() - label_baseline).abs() <= 1.0,
        "non-text child bottom {} should sit on baseline {}",
        rect.max_y(),
        label_baseline
    );
}

#[test]
fn wrapped_child_forwards_pane_size_through_accessibility_wrapper() {
    let width = State::new(Some(240.0_f32));
    let view = Rectangle
        .into_view()
        .pane_size(width.binding())
        .accessibility_label("sidebar");

    // Confirm `pane_size` propagates cleanly through `AccessibilityElement` via `wrapped_child`.
    let found = elg_ui::HSplitView::new()
        .pane(view)
        .pane(Rectangle)
        .into_view();
    let split_tree = TreeRef::new();
    let split_mount = Mount::new(&split_tree, &found, EnvironmentValues::new());
    split_tree.place(
        split_mount.root(),
        Point::default(),
        ProposedSize::from(Rect::new(0.0, 0.0, 600.0, 300.0).size()),
    );
    let first_pane = split_tree.children(split_mount.root())[0];
    assert!(near(split_tree.frame(first_pane).unwrap().width, 240.0));
}

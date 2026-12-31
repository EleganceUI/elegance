//! View-level keyframe animator tests: mount autoplay, trigger replay, active toggle,
//! multi-track transforms/effects, and hit-testing offset.

use elg_animation::{KeyframeProperty, KeyframeTimeline, Spring, set_frame_time};
use elg_geometry::{Point, ProposedSize, Rect};
use elg_paint::{Color, ShapeStyle, UnitPoint};
use elg_reactive::{State, flush_effects};
use elg_render::display::{Command, Layer, RectCommand};
use elg_ui::{
    AnimationExt, CubicKeyframe, EnvironmentValues, KeyframeTrack, LayoutExt, LinearKeyframe,
    Mount, MoveKeyframe, Rectangle, ShapeExt, SpringKeyframe, TreeRef,
};

fn red() -> Color {
    Color::new(1.0, 0.0, 0.0, 1.0)
}

fn square() -> elg_ui::View {
    Rectangle.fill(red()).frame(40.0, 20.0)
}

fn rect_of(command: &Command) -> &RectCommand {
    match command {
        Command::Rect(r) => r,
        other => panic!("expected Rect, got {other:?}"),
    }
}

fn only_layer(commands: &[Command]) -> &Layer {
    match commands {
        [Command::Layer(layer)] => layer,
        other => panic!("expected single Layer, got {other:?}"),
    }
}

fn mount_and_layout(view: &elg_ui::View) -> (TreeRef, Mount) {
    let tree = TreeRef::new();
    let mounted = Mount::new(&tree, view, EnvironmentValues::new());

    tree.size_that_fits(mounted.root(), ProposedSize::unspecified());
    tree.place(
        mounted.root(),
        Point::default(),
        ProposedSize::unspecified(),
    );

    (tree, mounted)
}

#[test]
fn autoplay_keyframe_animator_samples_tracks_over_time_and_stops_when_finished() {
    set_frame_time(10.0);

    let timeline = KeyframeTimeline::new()
        .track(
            KeyframeTrack::new(KeyframeProperty::OffsetX)
                .segment(LinearKeyframe::new(100.0, 1.0))
                .into_track(),
        )
        .track(
            KeyframeTrack::new(KeyframeProperty::Opacity)
                .segment(LinearKeyframe::new(0.2, 1.0))
                .into_track(),
        );
    let view = square().keyframe_animator(timeline);
    let (tree, mounted) = mount_and_layout(&view);

    let at_start = tree.paint(mounted.root(), 1.0);
    assert!(at_start.animating);
    assert_eq!(
        rect_of(&at_start.commands[0]).rect,
        Rect::new(0.0, 0.0, 40.0, 20.0)
    );

    set_frame_time(10.5);
    let at_mid = tree.paint(mounted.root(), 1.0);
    assert!(at_mid.animating);
    let mid_rect = rect_of(&at_mid.commands[0]);
    assert!((mid_rect.rect.x - 50.0).abs() < 1e-3);
    if let ShapeStyle::Color(color) = mid_rect.fill {
        assert!((color.a - 0.6).abs() < 1e-3);
    } else {
        panic!("expected color fill");
    }

    // Hit testing follows the animated offset.
    assert!(
        !tree
            .hit_test(mounted.root(), Point::new(60.0, 10.0))
            .is_empty()
    );
    assert!(
        tree.hit_test(mounted.root(), Point::new(5.0, 10.0))
            .is_empty()
    );

    set_frame_time(11.5);
    let at_end = tree.paint(mounted.root(), 1.0);
    assert!(!at_end.animating);
    assert!((rect_of(&at_end.commands[0]).rect.x - 100.0).abs() < 1e-3);

    set_frame_time(0.0);
}

#[test]
fn triggered_keyframe_animator_stays_idle_until_trigger_changes_and_replays() {
    set_frame_time(5.0);

    let trigger = State::new(0i32);
    let timeline = KeyframeTimeline::new().track(
        KeyframeTrack::new(KeyframeProperty::Rotation)
            .segment(LinearKeyframe::new(90.0, 1.0))
            .into_track(),
    );
    let view = square().keyframe_animator_with(timeline, |o| {
        o.trigger(trigger).anchor(UnitPoint::TOP_LEADING)
    });
    let (tree, mounted) = mount_and_layout(&view);

    // Idle before trigger changes.
    let idle = tree.paint(mounted.root(), 1.0);
    assert!(!idle.animating);
    assert!(matches!(idle.commands[0], Command::Rect(_)));

    // Trigger at t = 6.0.
    set_frame_time(6.0);
    trigger.set(1);
    flush_effects();

    set_frame_time(6.5);
    let mid = tree.paint(mounted.root(), 1.0);
    assert!(mid.animating);
    let transform = only_layer(&mid.commands).transform.expect("rotation layer");
    assert_eq!(transform.pivot, Point::new(0.0, 0.0));
    assert!((transform.b - 45.0_f32.to_radians().sin()).abs() < 1e-3);

    // Finishes at t = 7.5.
    set_frame_time(7.5);
    let done = tree.paint(mounted.root(), 1.0);
    assert!(!done.animating);

    // Re-triggers cleanly at t = 10.0.
    set_frame_time(10.0);
    trigger.set(2);
    flush_effects();

    set_frame_time(10.25);
    let replayed = tree.paint(mounted.root(), 1.0);
    assert!(replayed.animating);

    set_frame_time(0.0);
}

#[test]
fn when_active_keyframe_animator_plays_while_true_and_resets_when_false() {
    set_frame_time(2.0);

    let playing = State::new(false);
    let timeline = KeyframeTimeline::new().track(
        KeyframeTrack::new(KeyframeProperty::SkewX)
            .segment(CubicKeyframe::new(30.0, 1.0))
            .segment(SpringKeyframe::new(0.0, 0.5).spring(Spring::bouncy()))
            .segment(MoveKeyframe::new(15.0))
            .into_track(),
    );
    let view = square().keyframe_animator_with(timeline, |o| o.active(playing).repeating(true));
    let (tree, mounted) = mount_and_layout(&view);

    let off = tree.paint(mounted.root(), 1.0);
    assert!(!off.animating);
    assert!(matches!(off.commands[0], Command::Rect(_)));

    set_frame_time(3.0);
    playing.set(true);
    flush_effects();

    set_frame_time(3.5);
    let on = tree.paint(mounted.root(), 1.0);
    assert!(on.animating);
    let layer = only_layer(&on.commands);
    assert!(layer.transform.expect("skew").c > 0.0);

    set_frame_time(4.0);
    playing.set(false);
    flush_effects();

    let reset = tree.paint(mounted.root(), 1.0);
    assert!(!reset.animating);
    assert!(matches!(reset.commands[0], Command::Rect(_)));

    set_frame_time(0.0);
}

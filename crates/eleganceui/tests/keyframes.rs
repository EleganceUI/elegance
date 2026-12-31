//! End-to-end `elg!` DSL tests for `KeyframeTimeline`, `KeyframeTrack`, keyframe primitives,
//! leading-dot shorthand, and `.keyframe_animator*` view modifiers.

use eleganceui::prelude::*;

#[test]
fn keyframe_timeline_and_animator_work_in_elg_dsl_with_dot_shorthand() {
    set_frame_time(0.0);

    let timeline = elg! {
        KeyframeTimeline {
            KeyframeTrack(.offset_y) {
                LinearKeyframe(0, duration: 0.2)
                SpringKeyframe(-24, duration: 0.4, spring: .bouncy)
                MoveKeyframe(0)
            }
            KeyframeTrack(.rotation) {
                CubicKeyframe(45, duration: 0.3)
                CubicKeyframe(0, duration: 0.3)
            }
            KeyframeTrack(.scale) {
                SpringKeyframe(1.2, duration: 0.3, spring: .snappy)
                SpringKeyframe(1.0, duration: 0.3, spring: .smooth)
            }
        }
    };

    assert!((timeline.duration() - 0.6).abs() < 1e-4);

    let trigger = State::new(0i32);
    let active = State::new(true);
    let view = elg! {
        VStack(spacing: 8) {
            Rectangle()
                .fill(.accent)
                .frame(40, 40)
                .keyframe_animator(timeline.clone(), repeating: true, anchor: .bottom)
            Rectangle()
                .fill(.accent)
                .frame(40, 40)
                .keyframe_animator(timeline.clone(), trigger: trigger, delay: 0.05)
            Rectangle()
                .fill(.accent)
                .frame(40, 40)
                .keyframe_animator(timeline, active: active, repeating: true, autoreverses: true)
        }
    }
    .into_view();

    let tree = TreeRef::new();
    let mounted = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.size_that_fits(mounted.root(), ProposedSize::unspecified());
    tree.place(
        mounted.root(),
        Point::default(),
        ProposedSize::unspecified(),
    );

    set_frame_time(0.25);
    let list = tree.paint(mounted.root(), 1.0);

    assert!(list.animating);
    assert!(!list.commands.is_empty());

    set_frame_time(0.0);
}

//! A renderer with no thread, driven by the code that posts to it: the frames are drawn and
//! answered as a thread would, nothing in it waits, and a device that is lost ends it unless it may
//! replace the device.

use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand, Scene};
use elg_render::gpu::{GpuContext, GpuOptions};
use elg_render::{
    FrameMailbox, FrameOutcome, FrameResult, OffscreenPresenter, Prepared, Presenter, Record,
    RenderCommand, RenderThread, RenderWake, WindowFrame, WindowId,
};
use std::sync::{Arc, Mutex};

struct Inline {
    thread: RenderThread,
    mailbox: Arc<FrameMailbox<RenderCommand>>,
    record: Arc<Mutex<Record>>,
    lose_device: Arc<dyn Fn() + Send + Sync>,
}

/// An inline renderer on a real device with one window, or `None` where there is no adapter.
fn start(recover: bool) -> Option<Inline> {
    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            return None;
        }
    };

    let lose_device = context.loss_trigger();
    let (presenter, record) = OffscreenPresenter::new();
    let mailbox = Arc::new(FrameMailbox::new());

    let prepared = Prepared {
        context,
        first: Some((WindowId(1), Box::new(presenter) as Box<dyn Presenter>)),
    };
    let thread = RenderThread::start_inline(mailbox.clone(), prepared, recover).unwrap();

    Some(Inline {
        thread,
        mailbox,
        record,
        lose_device,
    })
}

fn bar(x: f32) -> Arc<Scene> {
    let command = Command::Rect(RectCommand {
        rect: Rect::new(x, 4.0, 10.0, 12.0),
        radii: CornerRadii::default(),
        fill: ShapeStyle::Color(Color::new(1.0, 0.0, 0.0, 1.0)),
        border: Color::CLEAR,
        border_width: 0.0,
    });

    Arc::new(Scene {
        size: Size::new(40.0, 20.0),
        scale: 1.0,
        background: Color::BLACK,
        commands: vec![command],
    })
}

impl Inline {
    fn post(&self, scene: &Arc<Scene>) -> u64 {
        let frame = WindowFrame::new(WindowId(1), (40, 20), 1.0, scene.clone());

        self.mailbox.post_frame(frame)
    }

    fn results(&self) -> Vec<FrameResult> {
        let mut out = Vec::new();

        self.mailbox.take_results(&mut out, false);

        out
    }

    fn shown(&self) -> u64 {
        self.record.lock().unwrap().count
    }
}

#[test]
fn a_frame_is_drawn_and_answered_when_the_renderer_is_driven_and_nothing_waits() {
    let Some(r) = start(true) else { return };

    assert!(r.thread.is_inline());

    let sequence = r.post(&bar(5.0));

    // Posting draws nothing: there is no thread to do it.
    assert_eq!(r.shown(), 0);
    assert!(!r.mailbox.is_done(sequence));

    assert_eq!(r.thread.drive(), RenderWake::Idle);

    assert_eq!(r.shown(), 1);
    assert!(r.mailbox.is_done(sequence));
    assert_eq!(
        r.results(),
        vec![FrameResult {
            window: WindowId(1),
            sequence,
            outcome: FrameOutcome::Presented,
            timings: Default::default(),
        }]
    );

    // The pixels are the frame's: red where the bar is.
    let pixels = r.record.lock().unwrap().pixels.clone();

    assert_eq!(
        &pixels[(8 * 40 + 8) * 4..(8 * 40 + 8) * 4 + 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(r.thread.turns(), 1);

    // Driven with nothing posted, it does nothing, and says it is idle.
    assert_eq!(r.thread.drive(), RenderWake::Idle);
    assert_eq!(r.thread.turns(), 1);

    assert_eq!(
        r.mailbox.blocked_waits(),
        0,
        "no call of the mailbox waited"
    );
    assert_eq!(r.thread.error(), None);
}

#[test]
fn stopping_an_inline_renderer_ends_it_and_lets_whoever_waits_go() {
    let Some(r) = start(true) else { return };

    r.post(&bar(5.0));
    r.thread.drive();

    assert!(!r.thread.is_finished());

    let mailbox = r.mailbox.clone();

    assert!(r.thread.stop());

    // The mailbox is closed: every sequence is done, and a post queues nothing.
    assert!(mailbox.is_done(u64::MAX));
}

#[test]
fn a_lost_device_ends_an_inline_renderer_that_may_not_replace_it() {
    let Some(r) = start(false) else { return };

    r.post(&bar(5.0));
    r.thread.drive();

    (r.lose_device)();

    let sequence = r.post(&bar(20.0));

    assert_eq!(r.thread.drive(), RenderWake::Idle);

    assert!(r.thread.is_finished());
    assert!(
        r.thread
            .error()
            .is_some_and(|error| error.to_string().contains("lost")),
        "{:?}",
        r.thread.error()
    );
    assert!(r.mailbox.is_done(sequence), "nobody is left waiting for it");
}

#[test]
fn a_lost_device_is_replaced_by_an_inline_renderer_that_may() {
    let Some(r) = start(true) else { return };

    r.post(&bar(5.0));
    r.thread.drive();

    (r.lose_device)();

    let sequence = r.post(&bar(20.0));

    r.thread.drive();

    assert!(!r.thread.is_finished());
    assert!(r.mailbox.is_done(sequence));
    assert!(r.shown() >= 2, "the frame after the loss was shown");
    assert_eq!(r.thread.error(), None);
}

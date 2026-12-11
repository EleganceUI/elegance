//! The view of a GPU image: black with the picture on it, the right way up for the origin of the
//! frames, and as big as the frames are.

mod common;

use common::Window;
use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::{ProposedSize, Rect, Size};
use elg_media::{GpuImage, GpuImageError, GpuImageFormat, GpuImageFrame, GpuImageOrigin};
use elg_render::display::{
    Command, ContentMode, ExternalFrame, ExternalImporter, ImportRequest, NativeFrame,
    ReleaseDelivery, ReleaseStatus, set_importer,
};
use elg_ui::{GpuImageView, IntoView};
use std::any::Any;
use std::sync::{Arc, Mutex};

/// The queue of tasks for the UI thread and the importer of the process are the process's: the
/// tests that use them take turns.
static TURN: Mutex<()> = Mutex::new(());

#[derive(Debug)]
struct Payload;

impl NativeFrame for Payload {
    fn validate(&self) -> Result<(), GpuImageError> {
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Debug)]
struct Imported;

impl ExternalFrame for Imported {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn retire(self: Box<Self>, release: ReleaseDelivery) {
        release.deliver(ReleaseStatus::Ok, None);
    }
}

struct Importer;

impl ExternalImporter for Importer {
    fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        Ok(Box::new(Imported))
    }
}

fn commands(window: &Window) -> Vec<Command> {
    window.tree.paint(window.root, 1.0).commands
}

fn video_of(commands: &[Command]) -> &elg_render::display::VideoCommand {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Video(video) => Some(video),
            Command::Clip(clip) => clip.children.iter().find_map(|c| match c {
                Command::Video(video) => Some(video),
                _ => None,
            }),
            _ => None,
        })
        .expect("a video")
}

#[test]
fn a_frame_whose_first_row_is_at_the_bottom_is_drawn_the_right_way_up() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let up = GpuImage::new(64, 32, GpuImageOrigin::TopLeft).unwrap();
    let down = GpuImage::new(64, 32, GpuImageOrigin::BottomLeft).unwrap();
    let shown = |image: &GpuImage| {
        let window = Window::sized(GpuImageView::new(image).into_view(), 200.0, 100.0);

        video_of(&commands(&window)).uv
    };

    assert_eq!(shown(&up), Rect::new(0.0, 0.0, 1.0, 1.0));
    assert_eq!(shown(&down), Rect::new(0.0, 1.0, 1.0, -1.0));
}

#[test]
fn the_view_fits_or_fills_on_black_and_is_as_big_as_the_image_says() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let image = GpuImage::new(64, 32, GpuImageOrigin::TopLeft).unwrap();
    let fit = Window::sized(GpuImageView::new(&image).into_view(), 200.0, 100.0);
    let fill = Window::sized(
        GpuImageView::new(&image)
            .mode(ContentMode::Fill)
            .into_view(),
        200.0,
        100.0,
    );
    let commands = commands(&fit);

    assert!(
        matches!(&commands[0], Command::Rect(rect) if rect.rect == Rect::new(0.0, 0.0, 200.0, 100.0)),
        "black first: {commands:?}"
    );
    assert_eq!(video_of(&commands).content_mode, Some(ContentMode::Fit));
    assert_eq!(
        video_of(&self::commands(&fill)).content_mode,
        Some(ContentMode::Fill)
    );

    // As big as the picture, until the frames say another size.
    let mut window = Window::fill(GpuImageView::new(&image).into_view());
    let size = |window: &Window| {
        window
            .tree
            .size_that_fits(window.root, ProposedSize::default())
    };

    assert_eq!(size(&window), Size::new(64.0, 32.0));

    set_importer(Some(Arc::new(Importer)));

    let sent = image.sender().publish(GpuImageFrame {
        format: GpuImageFormat::Rgba8,
        width: 96,
        height: 48,
        native: Box::new(Payload),
        token: 1,
        release: Box::new(|_| {}),
    });

    set_importer(None);

    assert!(sent.is_ok());

    run_ui_tasks();
    window.frame();

    assert_eq!(size(&window), Size::new(96.0, 48.0));
}

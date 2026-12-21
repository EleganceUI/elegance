//! The app's icon in the Dock: its badge is the label of the Dock tile, and a bar of progress is drawn over the
//! app's icon in a view that the tile shows in its place while there is one.

use super::super::shown_progress;
use crate::desktop::ProgressState;
use elg_core::log_warning;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBox, NSBoxType, NSColor, NSDockTile, NSImageView, NSTitlePosition, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

/// The bar as a part of the tile's size: its width, its height, and how far it is from the bottom.
const BAR_WIDTH: f64 = 0.8;
const BAR_HEIGHT: f64 = 0.1;
const BAR_BOTTOM: f64 = 0.12;

/// The view that shows the icon with a bar over it, and the part of the bar that fills.
struct Bar {
    view: Retained<NSView>,
    fill: Retained<NSBox>,
    track: NSRect,
}

thread_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

/// The Dock tile of the app; none off the main thread, which AppKit's objects belong to.
fn tile() -> Option<(MainThreadMarker, Retained<NSDockTile>)> {
    let Some(mtm) = MainThreadMarker::new() else {
        log_warning("desktop: the Dock is reached from the main thread only");

        return None;
    };

    Some((mtm, NSApplication::sharedApplication(mtm).dockTile()))
}

pub(super) fn set_badge(text: Option<String>) {
    let Some((_, tile)) = tile() else {
        return;
    };
    let label = text
        .filter(|text| !text.is_empty())
        .map(|text| NSString::from_str(&text));

    tile.setBadgeLabel(label.as_deref());
}

pub(super) fn set_progress(fraction: Option<f64>, state: ProgressState) {
    let Some((mtm, tile)) = tile() else {
        return;
    };

    let Some(shown) = shown_progress(fraction, state) else {
        BAR.with(|bar| *bar.borrow_mut() = None);
        tile.setContentView(None);
        tile.display();

        return;
    };

    BAR.with(|cell| {
        let mut cell = cell.borrow_mut();
        let bar = cell.get_or_insert_with(|| make_bar(mtm, tile.size()));
        let mut frame = bar.track;

        frame.size.width *= shown.clamp(0.0, 1.0);
        bar.fill.setFrame(frame);
        let color = if state == ProgressState::Error {
            NSColor::systemRedColor()
        } else {
            NSColor::controlAccentColor()
        };

        bar.fill.setFillColor(&color);
        tile.setContentView(Some(&bar.view));
    });

    tile.display();
}

/// A view of the tile's `size`: the app's icon, and over it the track of a bar and the box that fills it.
fn make_bar(mtm: MainThreadMarker, size: NSSize) -> Bar {
    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), size);
    let view = NSView::initWithFrame(NSView::alloc(mtm), bounds);

    if let Some(icon) = NSApplication::sharedApplication(mtm).applicationIconImage() {
        let image = NSImageView::imageViewWithImage(&icon, mtm);

        image.setFrame(bounds);
        view.addSubview(&image);
    }

    let track = NSRect::new(
        NSPoint::new(
            size.width * (1.0 - BAR_WIDTH) / 2.0,
            size.height * BAR_BOTTOM,
        ),
        NSSize::new(size.width * BAR_WIDTH, size.height * BAR_HEIGHT),
    );
    let radius = track.size.height / 2.0;
    let back = filled_box(mtm, track, radius);

    back.setFillColor(&NSColor::colorWithWhite_alpha(1.0, 0.85));
    back.setBorderColor(&NSColor::colorWithWhite_alpha(0.0, 0.3));
    back.setBorderWidth(1.0);
    view.addSubview(&back);

    let fill = filled_box(mtm, track, radius);

    view.addSubview(&fill);

    Bar { view, fill, track }
}

/// A box with no title that is a rounded rectangle of one colour.
fn filled_box(mtm: MainThreadMarker, frame: NSRect, radius: f64) -> Retained<NSBox> {
    let shape = NSBox::initWithFrame(NSBox::alloc(mtm), frame);

    shape.setBoxType(NSBoxType::Custom);
    shape.setTitlePosition(NSTitlePosition::NoTitle);
    shape.setBorderWidth(0.0);
    shape.setCornerRadius(radius);

    shape
}

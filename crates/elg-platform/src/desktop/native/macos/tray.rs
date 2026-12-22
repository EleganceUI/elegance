//! Tray icons, as items of the status bar of macOS (`NSStatusItem`): the picture in its button, the tooltip of the
//! button, and a menu that it opens. Each entry of the menu sends `chosen:` to an object of this module, with the
//! icon's number and the entry's in its tag; a check box is flipped here, and its item shows what it became.

use super::super::flip;
use crate::desktop::{TrayConfig, TrayEntry, TrayEntryKind, TrayEvent, TrayEvents, TrayId};
use elg_core::log_warning;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBitmapImageRep, NSControlStateValueOff, NSControlStateValueOn, NSDeviceRGBColorSpace,
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSSize, NSString};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

/// How high the picture is in the menu bar, in points.
const PICTURE_POINTS: f64 = 18.0;

/// The tag of an entry's item: the icon's number in the high half, the entry's in the low.
fn tag(icon: TrayId, entry: u32) -> isize {
    ((icon << 32) | u64::from(entry)) as isize
}

define_class!(
    // SAFETY: NSObject has no rules for a subclass, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgTrayTarget"]
    struct TrayTarget;

    impl TrayTarget {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            let tag = item.tag() as u64;

            chosen(tag >> 32, tag as u32, item);
        }
    }

    unsafe impl NSObjectProtocol for TrayTarget {}
);

impl TrayTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());

        // SAFETY: `init` of NSObject, on an object of a subclass that adds nothing to set up.
        unsafe { msg_send![super(this), init] }
    }
}

/// An icon in the status bar.
struct Icon {
    item: Retained<NSStatusItem>,
    menu: Vec<TrayEntry>,
    events: TrayEvents,
}

thread_local! {
    static ICONS: RefCell<HashMap<TrayId, Icon>> = RefCell::new(HashMap::new());
    /// What the entries send their action to, kept for as long as the thread lives: an item does not keep it.
    static TARGET: OnceCell<Retained<TrayTarget>> = const { OnceCell::new() };
}

fn main_thread() -> Option<MainThreadMarker> {
    let mtm = MainThreadMarker::new();

    if mtm.is_none() {
        log_warning("tray icon: the status bar is reached from the main thread only");
    }

    mtm
}

pub(super) fn create(id: TrayId, config: TrayConfig, events: TrayEvents) {
    let Some(mtm) = main_thread() else {
        return;
    };
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);

    if let Some(button) = item.button(mtm) {
        let picture = image_of(&config.picture);

        button.setImage(picture.as_deref());
        button.setToolTip(Some(&NSString::from_str(&config.tooltip)));
    }

    item.setMenu(Some(&menu_of(mtm, id, &config.menu)));
    ICONS.with(|icons| {
        icons.borrow_mut().insert(
            id,
            Icon {
                item,
                menu: config.menu,
                events,
            },
        )
    });
}

pub(super) fn set_tooltip(id: TrayId, tooltip: String) {
    let Some(mtm) = main_thread() else {
        return;
    };

    ICONS.with(|icons| {
        if let Some(button) = icons
            .borrow()
            .get(&id)
            .and_then(|icon| icon.item.button(mtm))
        {
            button.setToolTip(Some(&NSString::from_str(&tooltip)));
        }
    });
}

pub(super) fn set_menu(id: TrayId, menu: Vec<TrayEntry>) {
    let Some(mtm) = main_thread() else {
        return;
    };

    ICONS.with(|icons| {
        if let Some(icon) = icons.borrow_mut().get_mut(&id) {
            icon.item.setMenu(Some(&menu_of(mtm, id, &menu)));
            icon.menu = menu;
        }
    });
}

pub(super) fn remove(id: TrayId) {
    if main_thread().is_none() {
        return;
    }

    let icon = ICONS.with(|icons| icons.borrow_mut().remove(&id));

    if let Some(icon) = icon {
        NSStatusBar::systemStatusBar().removeStatusItem(&icon.item);
    }
}

pub(super) fn remove_all() {
    let all: Vec<TrayId> = ICONS.with(|icons| icons.borrow().keys().copied().collect());

    for id in all {
        remove(id);
    }
}

/// An entry of the icon with number `icon` was chosen: a check box is flipped, and the app is told.
fn chosen(icon: TrayId, entry: u32, item: &NSMenuItem) {
    let told = ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        let icon = icons.get_mut(&icon)?;
        let checked = flip(&mut icon.menu, entry);

        if let Some(now) = checked {
            item.setState(if now {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }

        Some((icon.events.clone(), checked))
    });

    // Told with no borrow held: what the app does may change the icons.
    if let Some((events, checked)) = told {
        events(TrayEvent { entry, checked });
    }
}

fn menu_of(mtm: MainThreadMarker, icon: TrayId, entries: &[TrayEntry]) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    let target = TARGET.with(|cell| cell.get_or_init(|| TrayTarget::new(mtm)).clone());
    let target: &AnyObject = target.as_ref();

    menu.setAutoenablesItems(false);

    for entry in entries {
        let item = match &entry.kind {
            TrayEntryKind::Separator => NSMenuItem::separatorItem(mtm),
            kind => {
                // SAFETY: `chosen:` is a method of the target; the strings are AppKit's.
                let item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(&entry.title),
                        Some(sel!(chosen:)),
                        &NSString::new(),
                    )
                };

                item.setEnabled(entry.enabled);
                item.setTag(tag(icon, entry.id));
                // SAFETY: the target is kept for as long as the thread lives, and answers `chosen:`.
                unsafe { item.setTarget(Some(target)) };

                match kind {
                    TrayEntryKind::Check { checked: true } => item.setState(NSControlStateValueOn),
                    TrayEntryKind::Submenu(inner) => {
                        item.setSubmenu(Some(&menu_of(mtm, icon, inner)));
                    }
                    _ => {}
                }

                item
            }
        };

        menu.addItem(&item);
    }

    menu
}

/// The picture as an image of AppKit, the height of the menu bar's pictures.
fn image_of(picture: &elg_render::display::Image) -> Option<Retained<NSImage>> {
    let width = usize::try_from(picture.width).ok()?;
    let height = usize::try_from(picture.height).ok()?;
    let row_bytes = width.checked_mul(4)?;
    let total_bytes = row_bytes.checked_mul(height)?;
    let width_isize = isize::try_from(width).ok()?;
    let height_isize = isize::try_from(height).ok()?;
    let row_bytes_isize = isize::try_from(row_bytes).ok()?;

    if width == 0 || height == 0 || picture.rgba.len() < total_bytes {
        return None;
    }

    // SAFETY: a bitmap that allocates its own pixels, of the size and layout that are written to it below.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width_isize,
            height_isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            row_bytes_isize,
            32,
        )
    }?;
    let data = bitmap.bitmapData();

    if data.is_null() {
        return None;
    }

    // SAFETY: the bitmap's own pixels, `total_bytes` bytes, which nothing else holds.
    let pixels = unsafe { std::slice::from_raw_parts_mut(data, total_bytes) };

    // The bitmap's alpha is premultiplied.
    for (to, from) in pixels.chunks_exact_mut(4).zip(picture.rgba.chunks_exact(4)) {
        let alpha = u16::from(from[3]);

        for channel in 0..3 {
            to[channel] = (u16::from(from[channel]) * alpha / 255) as u8;
        }

        to[3] = from[3];
    }

    let points = NSSize::new(
        PICTURE_POINTS * width as f64 / height as f64,
        PICTURE_POINTS,
    );
    let image = NSImage::initWithSize(NSImage::alloc(), points);

    image.addRepresentation(&bitmap);

    Some(image)
}

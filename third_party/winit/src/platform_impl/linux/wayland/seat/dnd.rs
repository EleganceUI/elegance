//! (Elegance) Files dragged from other clients and dropped on a window: the `wl_data_device` of each seat.
//!
//! A drag that offers `text/uri-list` is accepted as a copy as it enters a window. The list is asked for at once and
//! read through the event loop, never by blocking it (the client that drags may be this one), and its files are told
//! as `HoveredFile` once it is read, and as `DroppedFile` when the drag is dropped; a drag that leaves without a drop
//! is `HoveredFileCancelled`, as on X11. Where the drag is over the window is told as the pointer's place
//! (`CursorMoved`), which the compositor does not otherwise tell while it drags.

use std::io::{ErrorKind, Read};
use std::path::PathBuf;

use sctk::reexports::calloop::{PostAction, RegistrationToken};
use sctk::compositor::SurfaceData;
use sctk::data_device_manager::data_device::DataDeviceHandler;
use sctk::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use sctk::data_device_manager::data_source::DataSourceHandler;
use sctk::data_device_manager::WritePipe;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;
use sctk::reexports::client::protocol::wl_data_source::WlDataSource;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Connection, Proxy, QueueHandle};

use crate::dpi::{LogicalPosition, PhysicalPosition};
use crate::event::WindowEvent;
use crate::platform_impl::wayland::state::WinitState;
use crate::platform_impl::wayland::{self, DeviceId, WindowId};

const URI_LIST: &str = "text/uri-list";

/// The most of a list of files that is read (1 MiB): the rest is left out.
const MOST_LIST_BYTES: usize = 1024 * 1024;

/// The drag that is over a window of this client.
#[derive(Debug)]
pub struct Drag {
    window_id: WindowId,
    offer: DragOffer,
    /// What reads the list of files, while it does.
    reading: Option<RegistrationToken>,
    /// The files, once the list is read.
    paths: Option<Vec<PathBuf>>,
    /// The drag was dropped.
    dropped: bool,
}

impl WinitState {
    fn drag_position(&mut self, window_id: WindowId, x: f64, y: f64) {
        let Some(window) = self.windows.get_mut().get(&window_id) else {
            return;
        };
        let scale_factor = window.lock().unwrap().scale_factor();
        let position: PhysicalPosition<f64> = LogicalPosition::new(x, y).to_physical(scale_factor);
        let device_id = crate::event::DeviceId(crate::platform_impl::DeviceId::Wayland(DeviceId));

        self.events_sink.push_window_event(WindowEvent::CursorMoved { device_id, position }, window_id);
        self.dispatched_events = true;
    }

    /// Ends the drag that there is: told as called off where its files were told and it was not dropped.
    fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };

        if let Some(token) = drag.reading {
            self.loop_handle.remove(token);
        }

        if !drag.dropped && drag.paths.as_ref().is_some_and(|paths| !paths.is_empty()) {
            self.events_sink.push_window_event(WindowEvent::HoveredFileCancelled, drag.window_id);
            self.dispatched_events = true;
        }
    }

    /// The list of files of the drag was read.
    fn drag_list_read(&mut self, list: &[u8]) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let paths = paths_of_uri_list(list);
        let window_id = drag.window_id;

        drag.reading = None;

        for path in &paths {
            self.events_sink.push_window_event(WindowEvent::HoveredFile(path.clone()), window_id);
        }

        self.dispatched_events = true;

        let dropped = drag.dropped;

        drag.paths = Some(paths);

        if dropped {
            self.finish_drop();
        }
    }

    /// Tells the files of the drag that was dropped, and ends it.
    fn finish_drop(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };

        for path in drag.paths.unwrap_or_default() {
            self.events_sink.push_window_event(WindowEvent::DroppedFile(path), drag.window_id);
        }

        self.dispatched_events = true;
        drag.offer.finish();
        drag.offer.destroy();
    }
}

impl DataDeviceHandler for WinitState {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        data_device: &WlDataDevice,
        x: f64,
        y: f64,
        surface: &WlSurface,
    ) {
        self.end_drag();

        let Some(data) = data_device.data::<sctk::data_device_manager::data_device::DataDeviceData>()
        else {
            return;
        };
        let Some(offer) = data.drag_offer() else {
            return;
        };

        // A drag over the frame of a window is over the window.
        let parent = surface.data::<SurfaceData>().and_then(|data| data.parent_surface());
        let window_id = wayland::make_wid(parent.unwrap_or(surface));
        let has_files = offer.with_mime_types(|types| types.iter().any(|kind| kind == URI_LIST));

        if !has_files || !self.windows.get_mut().contains_key(&window_id) {
            offer.accept_mime_type(offer.serial, None);
            return;
        }

        offer.accept_mime_type(offer.serial, Some(URI_LIST.to_owned()));
        offer.set_actions(DndAction::Copy, DndAction::Copy);
        self.drag_position(window_id, x, y);

        let reading = offer.receive(URI_LIST.to_owned()).ok().and_then(|pipe| {
            let mut list = Vec::new();

            self.loop_handle
                .insert_source(pipe, move |_, file, state: &mut WinitState| {
                    let mut buffer = [0; 4096];

                    // SAFETY: the file is read, and not closed: the source owns it.
                    match unsafe { file.get_mut() }.read(&mut buffer) {
                        Ok(0) => {
                            state.drag_list_read(&list);
                            PostAction::Remove
                        },
                        Ok(read) => {
                            if list.len() < MOST_LIST_BYTES {
                                list.extend_from_slice(&buffer[..read]);
                            }
                            PostAction::Continue
                        },
                        Err(error) if error.kind() == ErrorKind::Interrupted => PostAction::Continue,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => PostAction::Continue,
                        Err(_) => {
                            state.drag_list_read(&list);
                            PostAction::Remove
                        },
                    }
                })
                .ok()
        });

        self.drag = Some(Drag { window_id, offer, reading, paths: None, dropped: false });
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        // A drop is followed by a leave: the drop is ended when its files are told.
        if self.drag.as_ref().is_some_and(|drag| !drag.dropped) {
            self.end_drag();
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if let Some(window_id) = self.drag.as_ref().map(|drag| drag.window_id) {
            self.drag_position(window_id, x, y);
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };

        drag.dropped = true;

        // The files are told once the list is read, where it is not yet.
        if drag.paths.is_some() {
            self.finish_drop();
        }
    }
}

impl DataOfferHandler for WinitState {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        offer: &mut DragOffer,
        _: DndAction,
    ) {
        offer.set_actions(DndAction::Copy, DndAction::Copy);
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

/// This client offers nothing to drag or paste through the data device: the clipboard is the app's own.
impl DataSourceHandler for WinitState {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: String,
        _: WritePipe,
    ) {
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

/// The local files of a `text/uri-list` (RFC 2483): a URI to a line, `#` for a comment, and of the URIs those of
/// `file:` with no host or `localhost`, with their escapes undone.
pub fn paths_of_uri_list(list: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(list)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(path_of_file_uri)
        .collect()
}

fn path_of_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);

    if !path.starts_with('/') {
        return None;
    }

    let bytes = unescape(path)?;

    Some(PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes)))
}

/// The bytes of `text` with its `%XX` escapes undone; none for an escape that is not one.
fn unescape(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();

    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' {
            let hex = std::str::from_utf8(after.get(..2)?).ok()?;

            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }

    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_files_of_a_uri_list_are_its_paths() {
        let list = b"# a comment\r\nfile:///home/a/My%20File.txt\r\nfile://localhost/tmp/b\r\n\
            https://example.com/c\r\nfile://other-host/d\r\nfile:///bad%2\r\n";

        assert_eq!(
            paths_of_uri_list(list),
            vec![PathBuf::from("/home/a/My File.txt"), PathBuf::from("/tmp/b")]
        );
    }
}

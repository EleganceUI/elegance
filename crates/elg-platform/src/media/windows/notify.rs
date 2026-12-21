//! The object that the media engine tells what happens to (`IMFMediaEngineNotify`), made by hand: a table of four
//! methods and a count of references. It only notes what it is told, in atomics that the thread of the engine reads;
//! the engine calls it on threads of its own.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaEngineNotify, IMFMediaEngineNotify_Vtbl, MF_MEDIA_ENGINE_EVENT_ENDED,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDDATA,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

/// What the engine said, for the thread of the engine.
#[derive(Default)]
pub(super) struct Events {
    /// Its first picture is decoded, and its length known.
    pub loaded: AtomicBool,
    /// It played to its end, and does not loop.
    pub ended: AtomicBool,
    /// The code of its error (`MF_MEDIA_ENGINE_ERR`), 0 for none, and the result that says more.
    pub error: AtomicU32,
    pub extended: AtomicI32,
}

#[repr(C)]
struct Notify {
    /// First, where COM looks for the table.
    table: *const IMFMediaEngineNotify_Vtbl,
    references: AtomicU32,
    events: Arc<Events>,
}

static TABLE: IMFMediaEngineNotify_Vtbl = IMFMediaEngineNotify_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: query_interface,
        AddRef: add_ref,
        Release: release,
    },
    EventNotify: event_notify,
};

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }

    // SAFETY: COM gives the identifier it asks for and a place for the answer.
    unsafe {
        if *iid == IUnknown::IID || *iid == IMFMediaEngineNotify::IID {
            add_ref(this);
            *out = this;

            S_OK
        } else {
            *out = std::ptr::null_mut();

            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a `Notify` that a reference keeps alive.
    let notify = unsafe { &*(this as *const Notify) };

    notify.references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: as above; the last reference frees it, made by `notify` with a `Box`.
    unsafe {
        let left = (*(this as *const Notify))
            .references
            .fetch_sub(1, Ordering::Release)
            - 1;

        if left == 0 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut Notify));
        }

        left
    }
}

unsafe extern "system" fn event_notify(
    this: *mut c_void,
    event: u32,
    first: usize,
    second: u32,
) -> HRESULT {
    // SAFETY: as above.
    let events = unsafe { &(*(this as *const Notify)).events };
    let event = event as i32;

    if event == MF_MEDIA_ENGINE_EVENT_LOADEDDATA.0 {
        events.loaded.store(true, Ordering::Release);
    } else if event == MF_MEDIA_ENGINE_EVENT_ENDED.0 {
        events.ended.store(true, Ordering::Release);
    } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
        events.extended.store(second as i32, Ordering::Release);
        events.error.store((first as u32).max(1), Ordering::Release);
    }

    S_OK
}

/// The object that tells `events` what the engine says.
pub(super) fn notify(events: Arc<Events>) -> IMFMediaEngineNotify {
    let object = Box::new(Notify {
        table: &TABLE,
        references: AtomicU32::new(1),
        events,
    });

    // SAFETY: an object that starts with its table and has one reference, which the interface owns.
    unsafe { IMFMediaEngineNotify::from_raw(Box::into_raw(object).cast()) }
}

//! Windows: cameras and video through Media Foundation.
//!
//! Its free functions are looked up when media is first used, and not linked: a program that imported them would not
//! start at all where Media Foundation is not installed (the N editions of Windows without the Media Feature Pack,
//! Windows Server without its feature), where it should only have no video. Its interfaces are called through their
//! tables of methods, which need no import.

mod camera;
mod notify;
mod video;

use elg_media::{CameraDevice, CameraEngine, CameraRequest, EngineHost, MediaBackend, VideoEngine};
use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFDXGIDeviceManager, IMFMediaSource, IMFMediaType,
    IMFSourceReader, MF_VERSION, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR};

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateMediaType = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateDxgiManager = unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT;
type EnumDeviceSources =
    unsafe extern "system" fn(*mut c_void, *mut *mut *mut c_void, *mut u32) -> HRESULT;
type CreateSourceReader =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;

/// The free functions of Media Foundation that are used, from `mfplat.dll`, `mf.dll` and `mfreadwrite.dll`.
struct Functions {
    create_attributes: CreateAttributes,
    create_media_type: CreateMediaType,
    create_dxgi_manager: CreateDxgiManager,
    enum_device_sources: EnumDeviceSources,
    create_source_reader: CreateSourceReader,
}

const MISSING: &str =
    "Media Foundation is not on this system (an N edition of Windows needs the Media Feature Pack)";

/// The library of the system called `name`.
fn library(name: &str) -> Result<HMODULE, String> {
    // SAFETY: a library of the system's folder, by its name; it stays loaded for the life of the program.
    unsafe { LoadLibraryExW(&HSTRING::from(name), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|_| MISSING.to_owned())
}

/// The function `name` of `module`, as the type `F` of a function.
///
/// # Safety
///
/// `F` is the type of the function of that name.
unsafe fn function<F: Copy>(module: HMODULE, name: &[u8]) -> Result<F, String> {
    // SAFETY: a name that ends with a zero, in a library that is loaded.
    let found = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }
        .ok_or_else(|| MISSING.to_owned())?;

    // SAFETY: what the caller says; a pointer to a function has the size of `F`.
    Ok(unsafe { std::mem::transmute_copy(&found) })
}

/// Loads the libraries, takes the functions and starts Media Foundation, once in the program.
fn load() -> Result<Functions, String> {
    let platform = library("mfplat.dll")?;
    let foundation = library("mf.dll")?;
    let readwrite = library("mfreadwrite.dll")?;

    // SAFETY: the functions of those libraries by their names, with the types of their declarations.
    unsafe {
        let startup: Startup = function(platform, b"MFStartup\0")?;

        startup(MF_VERSION, MFSTARTUP_FULL)
            .ok()
            .map_err(|error| format!("Media Foundation didn't start: {}", error.message()))?;

        Ok(Functions {
            create_attributes: function(platform, b"MFCreateAttributes\0")?,
            create_media_type: function(platform, b"MFCreateMediaType\0")?,
            create_dxgi_manager: function(platform, b"MFCreateDXGIDeviceManager\0")?,
            enum_device_sources: function(foundation, b"MFEnumDeviceSources\0")?,
            create_source_reader: function(readwrite, b"MFCreateSourceReaderFromMediaSource\0")?,
        })
    }
}

/// RAII COM apartment guard for a thread using Media Foundation.
struct ComGuard(bool);

impl ComGuard {
    fn enter() -> Self {
        // SAFETY: initialize MTA COM if this thread has no apartment yet; if it already has one
        // (`RPC_E_CHANGED_MODE`), `is_ok()` is false and `CoUninitialize` is not called.
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self(ok)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// The functions of Media Foundation, which is started in the program. Callers must hold a
/// [`ComGuard`] (or already have COM initialized on this thread).
fn functions() -> Result<&'static Functions, String> {
    static FUNCTIONS: OnceLock<Result<Functions, String>> = OnceLock::new();

    FUNCTIONS.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn failed(what: &str, error: windows::core::Error) -> String {
    format!("{what}: {}", error.message())
}

/// A store of attributes with room for `count`.
fn attributes(count: u32) -> Result<IMFAttributes, String> {
    let functions = functions()?;
    let mut made = std::ptr::null_mut();

    // SAFETY: the function of Media Foundation, which gives an interface that this owns.
    unsafe {
        (functions.create_attributes)(&mut made, count)
            .ok()
            .map_err(|error| failed("no attributes", error))?;

        if made.is_null() {
            return Err("no attributes".to_owned());
        }

        Ok(IMFAttributes::from_raw(made))
    }
}

fn media_type() -> Result<IMFMediaType, String> {
    let functions = functions()?;
    let mut made = std::ptr::null_mut();

    // SAFETY: as above.
    unsafe {
        (functions.create_media_type)(&mut made)
            .ok()
            .map_err(|error| failed("no media type", error))?;

        if made.is_null() {
            return Err("no media type".to_owned());
        }

        Ok(IMFMediaType::from_raw(made))
    }
}

/// A manager of a Direct3D device, and the token that its device is given with.
fn dxgi_manager() -> Result<(u32, IMFDXGIDeviceManager), String> {
    let functions = functions()?;
    let mut token = 0;
    let mut made = std::ptr::null_mut();

    // SAFETY: as above.
    unsafe {
        (functions.create_dxgi_manager)(&mut token, &mut made)
            .ok()
            .map_err(|error| failed("no manager of the device", error))?;

        if made.is_null() {
            return Err("no manager of the device".to_owned());
        }

        Ok((token, IMFDXGIDeviceManager::from_raw(made)))
    }
}

/// The devices that `attributes` ask for, each as the object that makes its source.
fn device_sources(attributes: &IMFAttributes) -> Vec<IMFActivate> {
    let Ok(functions) = functions() else {
        return Vec::new();
    };
    let mut list: *mut *mut c_void = std::ptr::null_mut();
    let mut count = 0;

    // SAFETY: the function of Media Foundation, which gives an array of interfaces that this owns, each of which it
    // takes, and frees the array.
    unsafe {
        if (functions.enum_device_sources)(attributes.as_raw(), &mut list, &mut count).is_err()
            || list.is_null()
        {
            return Vec::new();
        }

        let found = std::slice::from_raw_parts(list, count as usize)
            .iter()
            .filter(|device| !device.is_null())
            .map(|device| IMFActivate::from_raw(*device))
            .collect();

        CoTaskMemFree(Some(list as *const c_void));

        found
    }
}

/// A reader of the samples of `source`.
fn source_reader(
    source: &IMFMediaSource,
    attributes: &IMFAttributes,
) -> Result<IMFSourceReader, String> {
    let functions = functions()?;
    let mut made = std::ptr::null_mut();

    // SAFETY: the function of Media Foundation, which gives an interface that this owns.
    unsafe {
        (functions.create_source_reader)(source.as_raw(), attributes.as_raw(), &mut made)
            .ok()
            .map_err(|error| failed("the camera can't be read", error))?;

        if made.is_null() {
            return Err("the camera can't be read".to_owned());
        }

        Ok(IMFSourceReader::from_raw(made))
    }
}

/// What this system gives for media.
pub struct WindowsMedia;

impl MediaBackend for WindowsMedia {
    fn cameras(&self) -> Vec<CameraDevice> {
        camera::cameras()
    }

    fn open_camera(
        &self,
        request: &CameraRequest,
        host: EngineHost,
    ) -> Result<Box<dyn CameraEngine>, String> {
        Ok(Box::new(camera::MfCamera::new(request.clone(), host)))
    }

    fn open_video(&self, source: &str, host: EngineHost) -> Result<Box<dyn VideoEngine>, String> {
        Ok(Box::new(video::MfVideo::open(source, host)?))
    }
}

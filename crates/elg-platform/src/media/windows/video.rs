//! Video on Windows: Media Foundation's media engine (`IMFMediaEngine`, the player of the browsers of Windows)
//! decodes, plays the sound and keeps the pictures in time with it. It runs in its mode of serving frames: each new
//! picture is drawn by it into a texture of a Direct3D 11 device of its own, read back, and pushed to the player's
//! feed as BGRA.
//!
//! A thread of the engine owns all of it, in the apartment of many threads: the app's calls reach it as commands,
//! and it says where the video is through an atomic.

use super::notify::{Events, notify};
use super::{attributes, dxgi_manager, functions};
use elg_core::log_warning;
use elg_media::{EngineHost, VideoEngine, pack_frame};
use elg_render::display::{FrameData, PixelFormat};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_FLAG, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFMediaEngine, IMFMediaEngineClassFactory,
    MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_ERR_DECODE,
    MF_MEDIA_ENGINE_ERR_NETWORK, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED,
    MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, HRESULT};

/// How often the thread looks for a picture while the video plays: often enough for a display of 240 Hz.
const PLAYING_WAIT: Duration = Duration::from_millis(4);
/// How often it looks while the video is paused, when a picture comes only after a seek.
const PAUSED_WAIT: Duration = Duration::from_millis(30);

/// What the app asks of the engine.
enum Command {
    Play,
    Pause,
    Seek(f64),
    Volume(f64),
    Muted(bool),
    Looping(bool),
}

/// What the engine and its thread share.
#[derive(Default)]
struct Shared {
    /// Where it is, in seconds, as the bits of an f64.
    position: AtomicU64,
    /// The length in seconds, as the bits of an f64, 0 until it is known.
    duration: AtomicU64,
    /// It played to its end and was not asked to start over.
    ended: AtomicBool,
    stop: AtomicBool,
}

/// A video as Media Foundation plays it.
pub struct MfVideo {
    url: String,
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl MfVideo {
    /// Opens `url`, which is a full path or a URL, paused. What goes wrong afterwards is told to `host`.
    pub fn open(url: &str, host: EngineHost) -> Result<Self, String> {
        functions().map_err(|message| format!("can't play {url}: {message}"))?;

        let shared = Arc::new(Shared::default());
        let (commands, received) = mpsc::channel();
        let player = PlayerThread {
            url: url.to_owned(),
            host,
            shared: shared.clone(),
            commands: received,
        };
        let thread = std::thread::Builder::new()
            .name("Elegance video".to_owned())
            .spawn(move || player.run())
            .map_err(|error| format!("can't play {url}: {error}"))?;

        Ok(Self {
            url: url.to_owned(),
            commands,
            shared,
            thread: Some(thread),
        })
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

impl Drop for MfVideo {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);

        // The thread shuts the engine down and pushes nothing after it ends.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl VideoEngine for MfVideo {
    fn play(&mut self) {
        self.shared.ended.store(false, Ordering::Release);
        self.send(Command::Play);
    }

    fn pause(&mut self) {
        self.send(Command::Pause);
    }

    fn seek(&mut self, seconds: f64) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };

        self.shared.ended.store(false, Ordering::Release);
        self.shared
            .position
            .store(seconds.to_bits(), Ordering::Release);
        self.send(Command::Seek(seconds));
    }

    fn set_volume(&mut self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };

        self.send(Command::Volume(f64::from(volume)));
    }

    fn set_muted(&mut self, muted: bool) {
        self.send(Command::Muted(muted));
    }

    fn set_looping(&mut self, looping: bool) {
        self.send(Command::Looping(looping));
    }

    fn position(&self) -> Option<f64> {
        let key = if self.shared.ended.load(Ordering::Acquire) {
            &self.shared.duration
        } else {
            &self.shared.position
        };

        Some(f64::from_bits(key.load(Ordering::Acquire)))
    }
}

impl std::fmt::Debug for MfVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfVideo").field("url", &self.url).finish()
    }
}

/// A device of Direct3D 11 for the engine: of the GPU, or of WARP where the GPU has none that decodes video, and then
/// without decoding by the GPU.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let tries: [(D3D_DRIVER_TYPE, D3D11_CREATE_DEVICE_FLAG); 3] = [
        (
            D3D_DRIVER_TYPE_HARDWARE,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        ),
        (
            D3D_DRIVER_TYPE_WARP,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        ),
        (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
    ];

    for (driver, flags) in tries {
        let mut device = None;
        let mut context = None;

        // SAFETY: a device of the driver, with the outputs asked for.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };

        if let (Ok(()), Some(device), Some(context)) = (made, device, context) {
            return Ok((device, context));
        }
    }

    Err("no Direct3D 11 device for the video".to_owned())
}

/// The textures that a picture of one size is drawn into and read back from.
struct Targets {
    width: u32,
    height: u32,
    drawn: ID3D11Texture2D,
    read: ID3D11Texture2D,
}

fn texture(device: &ID3D11Device, width: u32, height: u32, read: bool) -> Option<ID3D11Texture2D> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if read {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if read {
            0
        } else {
            D3D11_BIND_RENDER_TARGET.0 as u32
        },
        CPUAccessFlags: if read {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        MiscFlags: 0,
    };
    let mut made = None;

    // SAFETY: a texture of the device, described here.
    unsafe { device.CreateTexture2D(&description, None, Some(&mut made)) }.ok()?;

    made
}

/// The media engine and what it draws with.
struct Player {
    engine: IMFMediaEngine,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    targets: Option<Targets>,
    /// The time of the last picture pushed, in units of 100 ns; none before the first and after a seek.
    last: Option<i64>,
}

impl Player {
    fn new(url: &str, events: Arc<Events>) -> Result<Self, String> {
        let (device, context) = device()?;
        let (token, manager) = dxgi_manager()?;
        let settings = attributes(3)?;

        // SAFETY: calls of Direct3D and Media Foundation with the objects made here; the device is protected for the
        // threads of the engine, which use it with this one.
        unsafe {
            if let Ok(multithread) = windows::core::Interface::cast::<ID3D11Multithread>(&context) {
                let _ = multithread.SetMultithreadProtected(true);
            }

            manager
                .ResetDevice(&device, token)
                .map_err(|error| format!("the video can't use the device: {}", error.message()))?;
            settings
                .SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify(events))
                .and_then(|()| settings.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager))
                .and_then(|()| {
                    settings.SetUINT32(
                        &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                        DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
                    )
                })
                .map_err(|error| format!("the video can't be set up: {}", error.message()))?;

            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|error| {
                        format!("Media Foundation has no media engine: {}", error.message())
                    })?;
            let engine = factory
                .CreateInstance(0, &settings)
                .map_err(|error| format!("no media engine: {}", error.message()))?;

            let _ = engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC);

            let source = source_url(url);
            engine
                .SetSource(&BSTR::from(source))
                .map_err(|error| error.message().to_string())?;

            Ok(Self {
                engine,
                device,
                context,
                targets: None,
                last: None,
            })
        }
    }

    fn apply(&mut self, command: Command, playing: &mut bool, looping: &mut bool) {
        // SAFETY: methods of the media engine; a failure leaves it as it was, which the next look shows.
        unsafe {
            let _ = match command {
                Command::Play => {
                    *playing = true;

                    self.engine.Play()
                }
                Command::Pause => {
                    *playing = false;

                    self.engine.Pause()
                }
                Command::Seek(seconds) => {
                    self.last = None;

                    self.engine.SetCurrentTime(seconds)
                }
                Command::Volume(volume) => self.engine.SetVolume(volume),
                Command::Muted(muted) => self.engine.SetMuted(muted),
                Command::Looping(on) => {
                    *looping = on;

                    self.engine.SetLoop(on)
                }
            };
        }
    }

    /// The picture that the engine has, when it is new: drawn, read back, and packed as BGRA.
    fn take_picture(&mut self) -> Option<FrameData> {
        // SAFETY: methods of the media engine and of the device's context, with textures of that device; the read
        // texture is mapped while it is read, and the rows read are within its mapping.
        unsafe {
            let time = self.engine.OnVideoStreamTick().ok()?;

            if self.last == Some(time) {
                return None;
            }

            let (mut width, mut height) = (0, 0);

            self.engine
                .GetNativeVideoSize(Some(&mut width), Some(&mut height))
                .ok()?;

            if width == 0 || height == 0 {
                return None;
            }

            let (drawn, read) = self.targets_of(width, height)?;
            let rect = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };

            self.engine
                .TransferVideoFrame(&drawn, None, &rect, None)
                .ok()?;
            self.context.CopyResource(&read, &drawn);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();

            self.context
                .Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;

            struct UnmapGuard<'a> {
                context: &'a ID3D11DeviceContext,
                resource: &'a ID3D11Texture2D,
            }

            impl Drop for UnmapGuard<'_> {
                fn drop(&mut self) {
                    // SAFETY: balances the successful `Map` call above.
                    unsafe { self.context.Unmap(self.resource, 0) };
                }
            }

            let _unmap = UnmapGuard {
                context: &self.context,
                resource: &read,
            };

            let pixels = if mapped.pData.is_null() {
                None
            } else {
                let length = (mapped.RowPitch as usize).checked_mul(height as usize)?;
                let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, length);
                pack_frame(PixelFormat::Bgra, bytes, width, height, mapped.RowPitch)
            };

            drop(_unmap);
            self.last = Some(time);

            Some(FrameData {
                format: PixelFormat::Bgra,
                width,
                height,
                pixels: pixels?.into(),
                matrix: None,
                full_range: true,
            })
        }
    }

    /// The textures (drawn and read back) for pictures of this size, made again when the size changes.
    fn targets_of(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<(ID3D11Texture2D, ID3D11Texture2D)> {
        let fits = self
            .targets
            .as_ref()
            .is_some_and(|targets| (targets.width, targets.height) == (width, height));

        if !fits {
            self.targets = Some(Targets {
                width,
                height,
                drawn: texture(&self.device, width, height, false)?,
                read: texture(&self.device, width, height, true)?,
            });
        }

        self.targets
            .as_ref()
            .map(|targets| (targets.drawn.clone(), targets.read.clone()))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: the engine lets go of its threads and of the callback, which it would otherwise keep.
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

/// The message for an error of the engine.
fn error_text(code: u32, extended: i32) -> String {
    let what = match code as i32 {
        code if code == MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED.0 => {
            "not a video that Windows can play, or not there"
        }
        code if code == MF_MEDIA_ENGINE_ERR_DECODE.0 => "it can't be decoded",
        code if code == MF_MEDIA_ENGINE_ERR_NETWORK.0 => "it can't be fetched",
        _ => "Media Foundation could not play it",
    };

    if extended < 0 {
        format!(
            "{what} ({})",
            windows::core::Error::from(HRESULT(extended)).message()
        )
    } else {
        what.to_owned()
    }
}

/// Converts a local Windows filesystem path to a percent-encoded `file:///` URL so `#`, `?`,
/// and `%` in filenames are not misinterpreted by `IMFMediaEngine::SetSource`.
fn source_url(source: &str) -> String {
    let has_scheme = source.find("://").is_some_and(|pos| {
        pos > 0
            && source.as_bytes()[0].is_ascii_alphabetic()
            && source.as_bytes()[1..pos]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    });
    if has_scheme {
        return source.to_owned();
    }

    let path = source.replace('\\', "/");
    let prefix = if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    let mut out = String::with_capacity(prefix.len() + path.len());
    out.push_str(prefix);

    for byte in path.bytes() {
        match byte {
            b'%' => out.push_str("%25"),
            b'#' => out.push_str("%23"),
            b'?' => out.push_str("%3F"),
            b' ' => out.push_str("%20"),
            _ if !(0x20..0x80).contains(&byte) => {
                use std::fmt::Write;
                let _ = write!(out, "%{byte:02X}");
            }
            _ => out.push(byte as char),
        }
    }

    out
}

/// The thread of the engine.
struct PlayerThread {
    url: String,
    host: EngineHost,
    shared: Arc<Shared>,
    commands: mpsc::Receiver<Command>,
}

impl PlayerThread {
    fn fail(&self, message: String) {
        let message = format!("can't play {}: {message}", self.url);

        log_warning(&format!("video: {message}"));
        self.host.set_error(message);
        self.host.set_playing(false);
    }

    fn run(self) {
        // COM and Media Foundation for this thread, uninitialized cleanly on thread exit.
        let _com = super::ComGuard::enter();
        if let Err(message) = functions() {
            return self.fail(message);
        }

        let events = Arc::new(Events::default());
        let mut player = match Player::new(&self.url, events.clone()) {
            Ok(player) => player,
            Err(message) => return self.fail(message),
        };
        let (mut ready, mut playing, mut looping) = (false, false, false);

        while !self.shared.stop.load(Ordering::Acquire) {
            if events.ended.swap(false, Ordering::AcqRel) && !looping {
                playing = false;
                self.shared.ended.store(true, Ordering::Release);
                self.host.set_playing(false);
            }

            for command in self.commands.try_iter() {
                player.apply(command, &mut playing, &mut looping);
            }

            let code = events.error.swap(0, Ordering::AcqRel);

            if code != 0 {
                self.fail(error_text(code, events.extended.load(Ordering::Acquire)));
                break;
            }

            if !ready && events.loaded.load(Ordering::Acquire) {
                ready = true;
                self.tell_ready(&player);
            }

            // SAFETY: a method of the media engine.
            let at = unsafe { player.engine.GetCurrentTime() };

            if at.is_finite() {
                self.shared
                    .position
                    .store(at.max(0.0).to_bits(), Ordering::Release);
            }

            if ready && let Some(frame) = player.take_picture() {
                self.host.frames().push_data(frame);
            }

            std::thread::sleep(if playing { PLAYING_WAIT } else { PAUSED_WAIT });
        }
    }

    fn tell_ready(&self, player: &Player) {
        // SAFETY: a method of the media engine.
        let duration = unsafe { player.engine.GetDuration() };
        let duration = if duration.is_finite() {
            duration.max(0.0)
        } else {
            0.0
        };

        self.shared
            .duration
            .store(duration.to_bits(), Ordering::Release);
        self.host.set_duration(duration);
        self.host.set_ready();
    }
}

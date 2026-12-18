//! The core with a backend that is only in memory: no GPU, no device, no real backend. If the core
//! reached for a real one, these would fail for want of an adapter; what they show is what the core
//! does with any backend.

use super::*;
use crate::backend::SharedImage;
use elegance::{GpuImageOrigin, NativeFrame, ReleaseStatus};
use elg_render::display::{
    ExternalFrame, ExternalImporter, ImportRequest, ReleaseDelivery, set_importer,
};
use std::any::Any;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

/// The importer of the process is shared by these tests.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Counters {
    made: AtomicUsize,
    dropped: AtomicUsize,
    waited: AtomicUsize,
}

impl Counters {
    fn get(counter: &AtomicUsize) -> usize {
        counter.load(Ordering::SeqCst)
    }
}

/// What the fake producer was asked to make, and how it behaves.
struct FakeProducer {
    counters: Arc<Counters>,
    sizes: Arc<Mutex<Vec<(u32, u32)>>>,
    /// Whether its frames say that the GPU signals the end of their work.
    signals: bool,
    max_dimension: u32,
}

impl Producer for FakeProducer {
    fn max_dimension(&self) -> u32 {
        self.max_dimension
    }

    fn create(&self, config: &Config) -> Result<Box<dyn SharedImage>, Error> {
        self.counters.made.fetch_add(1, Ordering::SeqCst);
        self.sizes
            .lock()
            .unwrap()
            .push((config.width, config.height));

        Ok(Box::new(FakeImage {
            counters: self.counters.clone(),
            signals: self.signals,
        }))
    }
}

struct FakeImage {
    counters: Arc<Counters>,
    signals: bool,
}

impl SharedImage for FakeImage {
    fn submit(&mut self, _: &mut Encode<'_>) -> Result<bool, Error> {
        Ok(self.signals)
    }

    fn wait(&mut self) -> Result<(), Error> {
        self.counters.waited.fetch_add(1, Ordering::SeqCst);

        Ok(())
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        Box::new(Payload { gpu_wait })
    }
}

impl Drop for FakeImage {
    fn drop(&mut self) {
        self.counters.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
struct Payload {
    gpu_wait: bool,
}

impl NativeFrame for Payload {
    fn validate(&self) -> Result<(), GpuImageError> {
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The renderer that imports the frames: it gives each back at once when it lets go of it, or holds
/// the releases to give back when the test says.
#[derive(Default)]
struct Renderer {
    hold: bool,
    refuses: Option<GpuImageError>,
    /// Refuses a frame that says the GPU signals it, as a renderer that cannot wait on the GPU does.
    refuses_gpu_wait: bool,
    held: Arc<Mutex<Vec<ReleaseDelivery>>>,
    imported: Arc<Mutex<Vec<bool>>>,
}

struct Imported {
    hold: bool,
    held: Arc<Mutex<Vec<ReleaseDelivery>>>,
}

impl std::fmt::Debug for Imported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Imported")
    }
}

impl ExternalFrame for Imported {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn retire(self: Box<Self>, release: ReleaseDelivery) {
        if self.hold {
            self.held.lock().unwrap().push(release);
        } else {
            release.deliver(ReleaseStatus::Ok, None);
        }
    }
}

impl ExternalImporter for Renderer {
    fn import(&self, request: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        let payload = request
            .native
            .as_any()
            .downcast_ref::<Payload>()
            .expect("the payload of the fake backend");

        if let Some(error) = self.refuses {
            return Err(error);
        }

        if self.refuses_gpu_wait && payload.gpu_wait {
            return Err(GpuImageError::Unsupported);
        }

        self.imported.lock().unwrap().push(payload.gpu_wait);

        Ok(Box::new(Imported {
            hold: self.hold,
            held: self.held.clone(),
        }))
    }
}

struct Setup {
    engine: Engine,
    _image: GpuImage,
    counters: Arc<Counters>,
    sizes: Arc<Mutex<Vec<(u32, u32)>>>,
    renderer: Arc<Renderer>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Setup {
    fn drop(&mut self) {
        set_importer(None);
    }
}

fn setup(renderer: Renderer, signals: bool, max_frames: usize) -> Setup {
    let lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let counters = Arc::new(Counters::default());
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let producer = FakeProducer {
        counters: counters.clone(),
        sizes: sizes.clone(),
        signals,
        max_dimension: 64,
    };
    let config = Config {
        width: 8,
        height: 4,
        origin: GpuImageOrigin::TopLeft,
        format: wgpu::TextureFormat::Rgba8Unorm,
        max_frames,
    };
    let (engine, image) = Engine::new(Box::new(producer), config).unwrap();
    let renderer = Arc::new(renderer);

    set_importer(Some(renderer.clone()));

    Setup {
        engine,
        _image: image,
        counters,
        sizes,
        renderer,
        _lock: lock,
    }
}

fn render(engine: &mut Engine) -> Result<(), Error> {
    engine.render(&mut |_, _, _| {})
}

#[test]
fn frames_in_flight_are_bounded_by_the_budget_and_a_given_back_frame_makes_room() {
    let renderer = Renderer {
        hold: true,
        ..Default::default()
    };
    let mut set = setup(renderer, false, 2);

    render(&mut set.engine).unwrap();
    render(&mut set.engine).unwrap();

    // The first frame is not shown any more, but the renderer has not said so: it still counts.
    assert_eq!(set.engine.in_flight(), 2);
    assert!(matches!(render(&mut set.engine), Err(Error::Busy)));
    assert_eq!(Counters::get(&set.counters.made), 2);

    let first = set.renderer.held.lock().unwrap().pop().unwrap();

    first.deliver(ReleaseStatus::Ok, None);

    assert_eq!(set.engine.in_flight(), 1);
    assert!(render(&mut set.engine).is_ok());
    assert_eq!(set.engine.in_flight(), 2);
}

#[test]
fn every_frame_is_released_once_and_freed_once() {
    let mut set = setup(Renderer::default(), false, 3);

    for _ in 0..10 {
        render(&mut set.engine).unwrap();
    }

    set.engine.clear();

    assert_eq!(set.engine.in_flight(), 0);
    assert_eq!(Counters::get(&set.counters.made), 10);
    assert_eq!(Counters::get(&set.counters.dropped), 10);
    assert_eq!(set.engine.quarantined(), 0);
}

#[test]
fn a_frame_given_back_in_a_state_that_is_not_trusted_is_kept_with_its_place() {
    let renderer = Renderer {
        hold: true,
        ..Default::default()
    };
    let mut set = setup(renderer, false, 1);

    render(&mut set.engine).unwrap();
    set.engine.clear();

    let release = set.renderer.held.lock().unwrap().pop().unwrap();

    release.deliver(ReleaseStatus::SyncFailed, None);

    assert_eq!(set.engine.quarantined(), 1);
    assert_eq!(set.engine.in_flight(), 1);
    // Neither freed nor given back: the renderer may still read it, and the place stays taken.
    assert_eq!(Counters::get(&set.counters.dropped), 0);
    assert!(matches!(render(&mut set.engine), Err(Error::Busy)));
}

#[test]
fn a_resize_makes_the_next_images_that_size() {
    let mut set = setup(Renderer::default(), false, 3);

    render(&mut set.engine).unwrap();
    set.engine.resize(16, 6).unwrap();

    // Zero, or more than the device makes: refused, and the size is the one before.
    for (width, height) in [(0, 6), (16, 0), (65, 6), (16, 65)] {
        assert!(matches!(
            set.engine.resize(width, height),
            Err(Error::InvalidConfig)
        ));
    }

    render(&mut set.engine).unwrap();

    assert_eq!(*set.sizes.lock().unwrap(), [(8, 4), (16, 6)]);
}

#[test]
fn a_frame_the_renderer_refuses_is_freed_and_its_place_is_free() {
    let renderer = Renderer {
        refuses: Some(GpuImageError::ImportFailed),
        ..Default::default()
    };
    let mut set = setup(renderer, false, 1);

    for _ in 0..3 {
        assert!(matches!(
            render(&mut set.engine),
            Err(Error::Publish(GpuImageError::ImportFailed))
        ));
        assert_eq!(set.engine.in_flight(), 0);
    }

    assert_eq!(Counters::get(&set.counters.made), 3);
    assert_eq!(Counters::get(&set.counters.dropped), 3);
}

#[test]
fn a_renderer_that_cannot_wait_on_the_gpu_is_given_a_frame_that_was_waited_for() {
    let renderer = Renderer {
        refuses_gpu_wait: true,
        ..Default::default()
    };
    let mut set = setup(renderer, true, 2);

    render(&mut set.engine).unwrap();

    // Offered with a signal first, which it refused; then finished on the CPU, which it took.
    assert_eq!(*set.renderer.imported.lock().unwrap(), [false]);
    assert_eq!(Counters::get(&set.counters.waited), 1);
}

#[test]
fn a_frame_whose_end_is_not_signalled_is_waited_for_on_the_cpu_before_it_is_offered() {
    let mut set = setup(Renderer::default(), false, 2);

    render(&mut set.engine).unwrap();

    assert_eq!(*set.renderer.imported.lock().unwrap(), [false]);
    assert_eq!(Counters::get(&set.counters.waited), 1);
}

#[test]
fn a_renderer_that_waits_on_the_gpu_is_not_made_to_wait_on_the_cpu() {
    let mut set = setup(Renderer::default(), true, 2);

    render(&mut set.engine).unwrap();

    assert_eq!(*set.renderer.imported.lock().unwrap(), [true]);
    assert_eq!(Counters::get(&set.counters.waited), 0);
}

#[test]
fn an_image_the_device_cannot_make_is_refused_before_anything_is_made() {
    let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let producer = FakeProducer {
        counters: Arc::default(),
        sizes: Arc::default(),
        signals: false,
        max_dimension: 4,
    };
    let config = Config {
        width: 8,
        height: 4,
        origin: GpuImageOrigin::TopLeft,
        format: wgpu::TextureFormat::Rgba8Unorm,
        max_frames: 1,
    };

    assert!(matches!(
        Engine::new(Box::new(producer), config),
        Err(Error::InvalidConfig)
    ));
}

//! The importer for frames in GPU memory follows the renderer: it is made when the render thread has
//! a device, made again for the next one when the device is lost, and taken away when the thread
//! ends, unless another has taken its place.

use elg_core::Error;
use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, ImportRequest, importer, set_importer,
};
use elg_render::gpu::{
    ExternalBackend, GpuContext, GpuOptions, announce_importer, set_external_backend,
};
use elg_render::{FrameMailbox, Prepared, RenderCommand, RenderThread};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Importer;

impl ExternalImporter for Importer {
    fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        Err(GpuImageError::Unsupported)
    }
}

/// The generations of the devices it was asked for.
#[derive(Default)]
struct Backend {
    made: Mutex<Vec<u64>>,
}

impl ExternalBackend for Backend {
    fn importer_for(&self, context: &GpuContext) -> Option<Arc<dyn ExternalImporter>> {
        self.made.lock().unwrap().push(context.generation());

        Some(Arc::new(Importer))
    }
}

type Lose = Arc<dyn Fn() + Send + Sync>;

fn start() -> Option<(RenderThread, Arc<FrameMailbox<RenderCommand>>, Lose)> {
    let mailbox = Arc::new(FrameMailbox::new());
    let lose: Arc<Mutex<Option<Lose>>> = Arc::default();
    let slot = lose.clone();
    let started = RenderThread::start_with_context(mailbox.clone(), move || {
        let context = GpuContext::new(GpuOptions::from_env()).map_err(|e: Error| e)?;

        *slot.lock().unwrap() = Some(context.loss_trigger());

        Ok(Prepared {
            context,
            first: None,
        })
    });

    match started {
        Ok(thread) => {
            let lose = lose.lock().unwrap().clone().unwrap();

            Some((thread, mailbox, lose))
        }
        Err(error) => {
            assert!(std::env::var("ELG_GPU_REQUIRED").is_err(), "{error}");
            eprintln!("skipping: {error}");

            None
        }
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);

    while !done() {
        assert!(Instant::now() < limit, "timed out waiting for {what}");

        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_importer_follows_the_device_of_the_render_thread_and_is_taken_away_with_it() {
    let backend = Arc::new(Backend::default());

    set_external_backend(Some(backend.clone()));

    let Some((thread, mailbox, lose)) = start() else {
        set_external_backend(None);

        return;
    };

    // Made for the first device, and the one in use.
    assert_eq!(*backend.made.lock().unwrap(), [0]);

    let first = importer().expect("an importer");

    // A lost device is replaced, and the importer is made for the new one.
    lose();
    mailbox.wake();
    wait_for("an importer for the new device", || {
        backend.made.lock().unwrap().len() == 2
    });

    assert_eq!(*backend.made.lock().unwrap(), [0, 1]);

    let second = importer().expect("an importer");

    assert!(!Arc::ptr_eq(&first, &second));

    // When the thread ends its importer goes.
    assert!(thread.stop());
    assert!(importer().is_none());

    // But not one that another renderer has put in its place.
    let (thread, _, _) = start().expect("a device, as there was one");
    let other: Arc<dyn ExternalImporter> = Arc::new(Importer);

    set_importer(Some(other.clone()));

    assert!(thread.stop());
    assert!(importer().is_some_and(|current| Arc::ptr_eq(&current, &other)));

    set_importer(None);
    set_external_backend(None);

    // Without a backend there is none to announce.
    assert!(
        GpuContext::new(GpuOptions::from_env())
            .ok()
            .and_then(|context| announce_importer(&context))
            .is_none()
    );
}

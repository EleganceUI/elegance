//! The backends that are compiled in, and the one place that says which.
//!
//! A backend is a module that implements [`Backend`]. This file (`backends/mod.rs`) is the only one in the crate that
//! names an operating system: which backends are built for which targets. AGENTS.md keeps the
//! operating systems in `elg-platform`; this crate is the producer side of what that crate imports,
//! and its backends are the same code per platform, so the registry is the one exception, and what
//! the rest of the crate does is chosen at run time by the API of the adapter.
//!
//! A backend for another API or system is a new module and one line in [`backends`].

use crate::Error;
use crate::backend::Backend;

#[cfg(target_os = "windows")]
mod dx12;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod frame;
#[cfg(target_os = "macos")]
mod metal;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod ready;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod scopes;
#[cfg(target_os = "linux")]
mod vulkan;

/// Every backend that is built for this target.
fn backends() -> Vec<&'static dyn Backend> {
    vec![
        #[cfg(target_os = "linux")]
        &vulkan::Vulkan,
        #[cfg(target_os = "macos")]
        &metal::Metal,
        #[cfg(target_os = "windows")]
        &dx12::Dx12,
    ]
}

/// The backend for the graphics API of `adapter`, or an error that names the API.
pub(crate) fn backend_for(adapter: &wgpu::Adapter) -> Result<&'static dyn Backend, Error> {
    let api = adapter.get_info().backend;

    backend_of(&backends(), api)
}

fn backend_of(
    backends: &[&'static dyn Backend],
    api: wgpu::Backend,
) -> Result<&'static dyn Backend, Error> {
    backends
        .iter()
        .copied()
        .find(|backend| backend.api() == api)
        .ok_or(Error::Unsupported(api))
}

/// The backend for the graphics API of `device`.
pub(crate) fn backend_of_device(device: &wgpu::Device) -> Result<&'static dyn Backend, Error> {
    backend_of(&backends(), device.adapter_info().backend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Opened, Producer};

    /// A backend for one API that opens nothing: it only has to be found.
    struct Named(wgpu::Backend);

    impl Backend for Named {
        fn api(&self) -> wgpu::Backend {
            self.0
        }

        fn open(&self, _: &wgpu::Adapter) -> Result<Opened, Error> {
            Err(Error::Device("not a real backend".into()))
        }

        unsafe fn attach(
            &self,
            _: &wgpu::Device,
            _: &wgpu::Queue,
        ) -> Result<Box<dyn Producer>, Error> {
            Err(Error::Device("not a real backend".into()))
        }
    }

    static VULKAN: Named = Named(wgpu::Backend::Vulkan);
    static METAL: Named = Named(wgpu::Backend::Metal);

    #[test]
    fn a_backend_is_chosen_by_the_api_of_the_adapter() {
        let backends: [&'static dyn Backend; 2] = [&VULKAN, &METAL];

        for api in [wgpu::Backend::Vulkan, wgpu::Backend::Metal] {
            assert_eq!(backend_of(&backends, api).unwrap().api(), api);
        }
    }

    #[test]
    fn an_api_that_no_backend_is_for_is_an_error_that_names_it() {
        let backends: [&'static dyn Backend; 1] = [&VULKAN];
        let error = backend_of(&backends, wgpu::Backend::Dx12).err().unwrap();

        assert!(matches!(error, Error::Unsupported(wgpu::Backend::Dx12)));
        assert!(error.to_string().contains("Dx12"), "{error}");
        assert!(backend_of(&[], wgpu::Backend::Vulkan).is_err());
    }
}

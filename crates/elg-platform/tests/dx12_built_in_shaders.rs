//! The shaders of the renderer that Elegance ships compiled for Direct3D 12 (`src/gpu_image/dx12/shaders.bin`, which a
//! device is given as it is made): every one that the renderer makes is there, so that no device compiles it. With
//! `ELG_WRITE_DX12_SHADERS=1` (`cargo xtask dx12-shaders`) the test writes them instead. A program of its own, as it
//! has wgpu compile with FXC for the whole process. Windows only: it is the only system with Direct3D 12.
#![cfg(all(windows, feature = "patched-wgpu-hal"))]

use elg_platform::gpu_image::backend;
use elg_render::gpu::{GpuContext, GpuOptions, make_every_pipeline, set_external_backend};
use std::path::PathBuf;

type Hal = wgpu::hal::api::Dx12;

/// One shader of the data that wgpu-hal reads out: its key, whose first part names the compiler, and its bytecode.
struct Entry<'a> {
    key: &'a [u8],
    code: &'a [u8],
}

fn take_u32(rest: &mut &[u8]) -> u32 {
    let (bytes, after) = rest.split_first_chunk::<4>().expect("whole data");

    *rest = after;

    u32::from_le_bytes(*bytes)
}

fn take_part<'a>(rest: &mut &'a [u8]) -> &'a [u8] {
    let len = take_u32(rest) as usize;
    let (part, after) = rest.split_at(len);

    *rest = after;

    part
}

/// The shaders of data of `stored_shaders`, in its order.
fn entries(data: &[u8]) -> Vec<Entry<'_>> {
    let mut rest = data
        .strip_prefix(b"ELGDXSH1".as_slice())
        .expect("the magic");
    let count = take_u32(&mut rest);

    (0..count)
        .map(|_| Entry {
            key: take_part(&mut rest),
            code: take_part(&mut rest),
        })
        .collect()
}

/// The data of `entries`, as `stored_shaders` writes it.
fn data_of(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut data = b"ELGDXSH1".to_vec();

    data.extend_from_slice(&(entries.len() as u32).to_le_bytes());

    for entry in entries {
        for part in [entry.key, entry.code] {
            data.extend_from_slice(&(part.len() as u32).to_le_bytes());
            data.extend_from_slice(part);
        }
    }

    data
}

/// The compiler that a key names first: "fxc", or "fxc debug" for a debug build of wgpu.
fn compiler(key: &[u8]) -> &[u8] {
    let mut rest = key;

    take_part(&mut rest)
}

fn shipped_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/gpu_image/dx12/shaders.bin")
}

/// A context on a Direct3D 12 adapter, or none where there is none.
fn dx12_context() -> Option<GpuContext> {
    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var_os("ELG_GPU_REQUIRED").is_none(),
                "no adapter: {error}"
            );
            eprintln!("skipping: {error}");

            return None;
        }
    };

    if context.info().backend != wgpu::Backend::Dx12 {
        eprintln!("skipping: {:?} is not Direct3D 12", context.info().backend);

        return None;
    }

    Some(context)
}

fn stored(context: &GpuContext) -> Vec<u8> {
    // SAFETY: the device is only read, while the guard is held.
    let hal = unsafe { context.device.as_hal::<Hal>() }.expect("a Direct3D 12 device");

    hal.stored_shaders()
}

#[test]
fn every_shader_of_the_renderer_comes_compiled() {
    // SAFETY: nothing else runs in this program yet: it is its only test, and it starts here.
    unsafe { std::env::set_var("WGPU_DX12_COMPILER", "fxc") };

    if std::env::var_os("ELG_WRITE_DX12_SHADERS").is_some() {
        write_shipped_shaders();

        return;
    }

    set_external_backend(backend());

    let Some(context) = dx12_context() else {
        return;
    };

    let given = entries(&stored(&context)).len();

    make_every_pipeline(&context);

    let after = stored(&context);
    let compiled = entries(&after).len() - given;

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
    assert_eq!(
        compiled, 0,
        "{compiled} shaders of the renderer are not among the {given} that Elegance ships compiled: run `cargo xtask \
         dx12-shaders` on Windows"
    );

    set_external_backend(None);
}

/// Compiles every shader of the renderer on a device that is given none, and writes them with those of the shipped
/// file that were compiled for the other kind of build (debug or not), which this one does not make.
fn write_shipped_shaders() {
    set_external_backend(None);

    let context = dx12_context().expect("a Direct3D 12 adapter to compile the shaders with");

    make_every_pipeline(&context);

    let made = stored(&context);
    let made = entries(&made);
    let ours = compiler(made.first().expect("shaders were compiled").key).to_vec();
    let shipped = std::fs::read(shipped_path()).unwrap_or_default();
    let others = entries(&shipped)
        .into_iter()
        .filter(|entry| compiler(entry.key) != ours.as_slice());
    let all: Vec<Entry<'_>> = made.into_iter().chain(others).collect();

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    std::fs::write(shipped_path(), data_of(&all)).expect("the shipped file written");

    eprintln!(
        "wrote {} shaders ({}) to {}",
        all.len(),
        String::from_utf8_lossy(&ours),
        shipped_path().display()
    );
}

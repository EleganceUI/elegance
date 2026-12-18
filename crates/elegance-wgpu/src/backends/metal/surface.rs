//! The memory of one Metal frame: an IOSurface, and the Metal texture over it.

use super::Hal;
use crate::{Config, Error};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained};
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth,
};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage,
};

pub(super) type MetalTexture = Retained<ProtocolObject<dyn MTLTexture>>;

fn is_bgra(config: &Config) -> bool {
    config.format == wgpu::TextureFormat::Bgra8Unorm
}

/// A surface of the size of `config`, four bytes to a pixel, in the order of the format.
pub(super) fn make_surface(config: &Config) -> Result<CFRetained<IOSurfaceRef>, Error> {
    let order = if is_bgra(config) { *b"BGRA" } else { *b"RGBA" };
    let values = [
        CFNumber::new_i64(config.width.into()),
        CFNumber::new_i64(config.height.into()),
        CFNumber::new_i64(4),
        CFNumber::new_i64(u32::from_be_bytes(order).into()),
    ];
    // SAFETY: the keys are constants of the framework.
    let keys = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    let dictionary = CFDictionary::from_slices(&keys, &values.each_ref().map(|value| &**value));

    // SAFETY: the dictionary is of the keys and the number values that a surface is made from.
    unsafe { IOSurfaceRef::new(dictionary.as_ref()) }.ok_or(Error::Allocation)
}

/// The Metal texture over `surface`, to draw into and to sample.
pub(super) fn make_texture(
    device: &wgpu::Device,
    surface: &IOSurfaceRef,
    config: &Config,
) -> Result<MetalTexture, Error> {
    // SAFETY: the device is only read, while the guard is held.
    let hal = unsafe { device.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Metal))?;
    let descriptor = MTLTextureDescriptor::new();

    descriptor.setTextureType(MTLTextureType::Type2D);
    descriptor.setPixelFormat(if is_bgra(config) {
        MTLPixelFormat::BGRA8Unorm
    } else {
        MTLPixelFormat::RGBA8Unorm
    });
    // SAFETY: the size is not zero, and is checked against the limit of the device.
    unsafe {
        descriptor.setWidth(config.width as usize);
        descriptor.setHeight(config.height as usize);
    }
    descriptor.setStorageMode(MTLStorageMode::Shared);
    descriptor.setUsage(
        MTLTextureUsage::RenderTarget
            | MTLTextureUsage::ShaderRead
            | MTLTextureUsage::PixelFormatView,
    );

    hal.raw_device()
        .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
        .ok_or(Error::Allocation)
}

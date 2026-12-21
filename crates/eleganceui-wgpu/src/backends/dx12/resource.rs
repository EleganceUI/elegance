//! The memory of one DX12 frame: a shared texture and a shared fence, and their handles.

use crate::{Config, Error};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FENCE_FLAG_SHARED, D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
    D3D12_RESOURCE_STATE_COMMON, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12Device, ID3D12DeviceChild,
    ID3D12Fence, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::core::PCWSTR;

/// What `CreateSharedHandle` needs of the access to a D3D12 object (`GENERIC_ALL`).
const GENERIC_ALL: u32 = 0x1000_0000;

/// A committed texture of the size and the format of `config`, in the common state, that can be
/// shared and drawn into on one device and read on another.
pub(super) fn make_texture(
    device: &ID3D12Device,
    config: &Config,
) -> Result<ID3D12Resource, Error> {
    // The format is a typed one: the importer reads the format of the resource, and does not take a
    // typeless one.
    let format = if config.format == wgpu::TextureFormat::Bgra8Unorm {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        DXGI_FORMAT_R8G8B8A8_UNORM
    };
    let description = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: config.width.into(),
        Height: config.height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
            | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
        ..Default::default()
    };
    let mut resource = None;

    // SAFETY: the descriptions live until the call returns.
    unsafe {
        device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_SHARED,
            &description,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut resource,
        )
    }
    .map_err(|_| Error::Allocation)?;

    resource.ok_or(Error::Allocation)
}

/// A fence that the producer's queue signals and the renderer's waits for.
pub(super) fn make_fence(device: &ID3D12Device) -> Result<ID3D12Fence, Error> {
    // SAFETY: the device is a live one.
    unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_SHARED) }.map_err(|_| Error::Allocation)
}

/// An NT handle for `object`, which the producer keeps open until the frame is let go of.
pub(super) fn shared_handle(
    device: &ID3D12Device,
    object: &ID3D12DeviceChild,
) -> Result<OwnedHandle, Error> {
    // SAFETY: the object is a live one of this device, shareable by the flags it was made with.
    let handle = unsafe { device.CreateSharedHandle(object, None, GENERIC_ALL, PCWSTR::null()) }
        .map_err(|_| Error::Allocation)?;

    // SAFETY: the handle is new, and is ours.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

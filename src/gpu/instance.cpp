// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "gpu/instance.h"

#include "core/profile.h"
#include "gpu/system.h"
#include "gpu/webgpu.h"

#include <elg/error.h>

#include <dawn/native/DawnNative.h>
#include <webgpu/webgpu_cpp.h>

#include <atomic>
#include <cstdint>
#include <iterator>

namespace elg::detail::gpu {

Instance::Instance() : instance_(std::make_unique<wgpu::Instance>()) {
    // WaitAny with a timeout: requesting the adapter and device, and waiting for the GPU.
    const wgpu::InstanceFeatureName features[] = {wgpu::InstanceFeatureName::TimedWaitAny};
    wgpu::InstanceDescriptor descriptor;
    descriptor.requiredFeatureCount = std::size(features);
    descriptor.requiredFeatures = features;
    *instance_ = create_instance(descriptor);
    if (!*instance_) {
        throw GpuError("WebGPU is not available: the instance could not be created");
    }
}

Instance::Instance(AdapterIds ids) : ids_(ids), instance_(std::make_unique<wgpu::Instance>()) {
    if (ids.named()) {
        // Dawn's native API lists the adapters of an instance it makes itself, so the instance is made through it: to
        // choose among the system's GPUs by their ids.
        const wgpu::InstanceFeatureName features[] = {wgpu::InstanceFeatureName::TimedWaitAny};
        wgpu::InstanceDescriptor descriptor;
        descriptor.requiredFeatureCount = std::size(features);
        descriptor.requiredFeatures = features;
        native_ = create_native_instance(descriptor);
        WGPUInstance raw = native_->Get();
        wgpuInstanceAddRef(raw);
        *instance_ = wgpu::Instance::Acquire(raw);
    } else {
        const wgpu::InstanceFeatureName features[] = {wgpu::InstanceFeatureName::TimedWaitAny};
        wgpu::InstanceDescriptor descriptor;
        descriptor.requiredFeatureCount = std::size(features);
        descriptor.requiredFeatures = features;
        *instance_ = create_instance(descriptor);
    }
    if (!*instance_) {
        throw GpuError("WebGPU is not available: the instance could not be created");
    }
}

std::optional<wgpu::Adapter> Instance::find_adapter(const wgpu::RequestAdapterOptions& options) const {
    if (!native_) {
        return std::nullopt;
    }
    for (const dawn::native::Adapter& candidate : native_->EnumerateAdapters(&options)) {
        WGPUAdapter raw = candidate.Get();
        wgpuAdapterAddRef(raw);
        wgpu::Adapter adapter = wgpu::Adapter::Acquire(raw);
        wgpu::AdapterInfo info;
        adapter.GetInfo(&info);
        if ((ids_.vendor == 0 || ids_.vendor == info.vendorID) && (ids_.device == 0 || ids_.device == info.deviceID)) {
            return adapter;
        }
    }
    return std::nullopt;
}

namespace {
std::atomic<std::uint64_t> g_waits{0};
} // namespace

std::uint64_t Instance::waits() noexcept {
    return g_waits.load();
}

void Instance::wait(wgpu::Future future) const {
    ELG_ZONE("Wait for GPU");
    g_waits.fetch_add(1);
    constexpr std::uint64_t kTimeout = 5'000'000'000; // nanoseconds
    const wgpu::WaitStatus status = instance_->WaitAny(future, kTimeout);
    if (status == wgpu::WaitStatus::TimedOut) {
        throw DeviceLost("the GPU didn't answer for 5 seconds: the device is treated as lost");
    }
    if (status != wgpu::WaitStatus::Success) {
        throw_gpu_error("wait for the GPU");
    }
}

wgpu::Surface Instance::create_surface(const SurfaceSource& source) const {
    using Kind = SurfaceSource::Kind;
    wgpu::SurfaceSourceWindowsHWND win32;
    wgpu::SurfaceSourceMetalLayer metal;
    wgpu::SurfaceSourceXlibWindow xlib;
    wgpu::SurfaceSourceWaylandSurface wayland;
    wgpu::SurfaceDescriptor descriptor;
    switch (source.kind) {
    case Kind::win32:
        win32.hinstance = source.display;
        win32.hwnd = source.handle;
        descriptor.nextInChain = &win32;
        break;
    case Kind::metal:
        metal.layer = source.handle;
        descriptor.nextInChain = &metal;
        break;
    case Kind::xlib:
        xlib.display = source.display;
        xlib.window = source.xlib_window;
        descriptor.nextInChain = &xlib;
        break;
    case Kind::wayland:
        wayland.display = source.display;
        wayland.surface = source.handle;
        descriptor.nextInChain = &wayland;
        break;
    case Kind::none: throw GpuError("the window has nothing to draw into");
    }
    wgpu::Surface surface = instance_->CreateSurface(&descriptor);
    if (!surface) {
        throw_gpu_error("create a window surface");
    }
    return surface;
}

Instance::~Instance() = default;

const wgpu::Instance& Instance::handle() const noexcept {
    return *instance_;
}

} // namespace elg::detail::gpu

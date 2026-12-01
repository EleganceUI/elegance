// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_GPU_INSTANCE_H
#define ELG_GPU_INSTANCE_H

#include "gpu/webgpu_types.h"

#include <cstdint>
#include <optional>
#include "gpu/surface_source.h"

#include <elg/error.h>

#include <memory>

namespace dawn::native {
class Instance;
} // namespace dawn::native

namespace elg::detail::gpu {

// An adapter named by its PCI vendor and device ids (ELGSPEC-0038.R10); 0 is any.
struct AdapterIds {
    std::uint32_t vendor = 0;
    std::uint32_t device = 0;
    [[nodiscard]] bool named() const noexcept { return vendor != 0 || device != 0; }
};

// The GPU device was lost, or didn't answer for 5 seconds, which counts as lost (ELGSPEC-0002.R12).
// The renderer then starts over on a new device (ELGSPEC-0025.R4).
class DeviceLost : public GpuError {
public:
    using GpuError::GpuError;
};

// The WebGPU instance. Lives on the render thread, which creates every GPU object, window
// surfaces included (from handles the UI thread's windows hand over, design.md §15).
class Instance {
public:
    Instance();
    // An instance whose devices are made on the adapter that `ids` name, which Dawn's native API finds among the
    // system's (Device does); with no ids it is the same as Instance().
    explicit Instance(AdapterIds ids);
    ~Instance();

    Instance(const Instance&) = delete;
    Instance& operator=(const Instance&) = delete;
    Instance(Instance&&) = delete;
    Instance& operator=(Instance&&) = delete;

    [[nodiscard]] const wgpu::Instance& handle() const noexcept;

    // Blocks until `future` (from a WaitAnyOnly callback) has completed, for at most 5 seconds:
    // after that, throws DeviceLost.
    void wait(wgpu::Future future) const;
    // How many times any instance has waited for the GPU (wait()), for tests that check that a call doesn't.
    [[nodiscard]] static std::uint64_t waits() noexcept;

    // The ids it was made for.
    [[nodiscard]] const AdapterIds& adapter_ids() const noexcept { return ids_; }
    // The first adapter that `options` allow whose ids are the ones it was made for, or none.
    [[nodiscard]] std::optional<wgpu::Adapter> find_adapter(const wgpu::RequestAdapterOptions& options) const;

    // A surface for a window. The window must outlive it.
    [[nodiscard]] wgpu::Surface create_surface(const SurfaceSource& source) const;

private:
    AdapterIds ids_;
    std::unique_ptr<dawn::native::Instance> native_; // when made for ids: the instance_ is its; ends after it
    std::unique_ptr<wgpu::Instance> instance_;
};

} // namespace elg::detail::gpu

#endif // ELG_GPU_INSTANCE_H

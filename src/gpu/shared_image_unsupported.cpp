// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The shared images of embedding mode where the platform has none to offer (everywhere but Mikros): a host there has
// no kind to share an image of.

#include "gpu/shared_image_import.h"

#include <elg/error.h>

namespace elg::detail::gpu {

void add_shared_features(const wgpu::Adapter&, std::vector<wgpu::FeatureName>&) {}

SharedCapabilities shared_capabilities(const Device&) {
    return {};
}

std::unique_ptr<SharedImage> import_shared_image(const Device&, const SharedImageDescriptor&) {
    throw UsageError("no image can be shared on this platform: its device reports no kind of image to share");
}

std::unique_ptr<SharedTimeline> import_shared_timeline(const Device&, std::uint32_t, std::uint32_t) {
    throw UsageError("no timeline can be shared on this platform: its device reports no kind of timeline to share");
}

} // namespace elg::detail::gpu
